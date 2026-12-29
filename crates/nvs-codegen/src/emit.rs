//! Emits one [`nvs_ir::Function`] as Cranelift IR.
//!
//! The whole file is a walk of already-checked, already-lowered input: by the
//! time an [`nvs_ir::ir::Function`] reaches here, `nvs_types::check_program`
//! has proven it well-typed and `nvs_ir::lower` has settled every operand's
//! representation. Nothing is re-checked; a shape this slice cannot lower is a
//! [`CodegenError::Unsupported`] naming it, never a diagnostic — and a shape
//! no lowering can *construct* is a [`CodegenError::Internal`] instead, so
//! that `bun nv holes`'s inventory of what the language still refuses holds
//! only entries a session could close. [`internal`] is the one spelling.
//!
//! # One walk, any `Module`
//!
//! Nothing in this file names a concrete module. The walk takes
//! `&mut dyn Module`, so the same emission serves the in-process
//! [`cranelift_jit::JITModule`] and the object product
//! `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header` caches: the
//! object backend is a second `Module` and never a second lowering, because a
//! second lowering would be a second semantics. Dynamic dispatch is affordable
//! for the same reason the rest of this walk is — every call through the trait
//! is a `declare_*` or a `make_signature` on the cold compile path, and none of
//! them is on a request path at all.
//!
//! # Blocks and phis
//!
//! [`nvs_ir::ir::InstKind::Phi`] becomes a Cranelift block parameter. The IR
//! always emits a block's phis as a prefix of its instruction list — every
//! producer in `nvs_ir::lower` writes them into a freshly created merge or
//! loop-header block before anything else — so the translation is positional:
//! the *n*th leading phi is the *n*th block parameter, and every jump into
//! that block supplies its own incoming value for each. A phi appearing after
//! a non-phi instruction would break that correspondence, so it is rejected
//! rather than silently mistranslated.
//!
//! # The status check
//!
//! Every call this file emits — a runtime helper, `nvs_safepoint` — is
//! followed by the compare-and-branch `rule:errors/propagation`
//! puts in place of a landing pad, and a non-`OK` status returns onward
//! unchanged. `nvs_probe_stmt`, `nvs_probe_edge`, `nvs_copy_count` and the refcount primitives
//! are the exceptions, and only because they return no status at all: none of them can fail.
//!
//! # A runtime call that is not a helper
//!
//! Some symbols this file calls take neither `rule:errors/propagation`'s helper convention nor
//! the status check above: `nvs_str_eq`, `nvs_array_eq`, `nvs_float_pow` and
//! the refcount primitives. The rule they share is that the operand
//! *representation* is already statically known at the emit site and the
//! operation is total, so the convention's price — marshalling each argument
//! into a stack slot of tagged `nvs_runtime::Value`s, reading the result back
//! out of an out-slot, and branching on a status that is always `OK` — would
//! buy nothing. Each gets a two-argument signature of its own in
//! `crate::Signatures` instead.
//!
//! `nvs_float_pow` is the one of those that had a real alternative, so it is
//! worth naming: `rule:types/arithmetic`'s `**` over two `float`s could have been one
//! more `nvs_ir::Helper`. It is not, because Cranelift has no `fpow`
//! instruction and no `LibCall::Pow` either — the row has to be *some* call,
//! and given that, the cheap shape is the honest one. AGENTS.md's priority
//! ordering puts latency (3) above simplicity (4), and the cost is one
//! `Signature`, one `RuntimeSig` arm and a small runtime module. The
//! integer row of the same operator stays inline as a square-and-multiply
//! loop; see `Emitter::emit_int_pow`.

use cranelift::prelude::*;
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module};
use nvs_ir::Ty;
use nvs_ir::ids::{BlockId, ValueId};
use nvs_ir::ir::{
    AbsentKey, BasicBlock, BinOp, ConcatPart, Function, Helper, Inst, InstKind, PartKind,
    Terminator, TestedClass, UnOp,
};
use nvs_runtime::{
    DEBUG_FLAGS_OFFSET, DEBUG_FRAMES_OFFSET, DEBUG_STEP_OFFSET, DEPRECATED_OFFSET,
    Decimal as NvsDecimal, FRAME_CALLER_OFFSET, FRAME_FUNCTION_OFFSET, FRAME_RECORD_SIZE,
    FRAME_SITE_OFFSET, FRAME_SLOT_COUNT_OFFSET, FRAME_SLOTS_OFFSET, LENT_CALL_OFFSET, OK,
    RELEASE_HOLD_OFFSET, SAFEPOINT_OFFSET, STACK_LIMIT_OFFSET, StrPart, THROWN, Tag,
    Value as NvsValue,
};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::pieces::Read;
use crate::ty::{clif_ty, tag_of};
use crate::{Classes, CodegenError, Signatures};

/// Size of one 16-byte [`nvs_runtime::Value`], as an offset multiplier.
const VALUE_SIZE: i32 = 16;

/// `align_shift` for a 16-byte-aligned stack slot: 2^4 == 16.
const VALUE_ALIGN_SHIFT: u8 = 4;

/// Size of one raw pointer, as an offset multiplier. This JIT compiles for
/// 64-bit targets only, which is the same assumption every `AbiParam::new(ptr)`
/// in [`crate::Sigs`] already makes.
const POINTER_SIZE: i32 = 8;

/// `align_shift` for an 8-byte-aligned stack slot: 2^3 == 8.
const POINTER_ALIGN_SHIFT: u8 = 3;

/// [`nvs_runtime::IMMORTAL_REFCOUNT`] as the `i64` immediate the inline count
/// update compares against.
#[expect(
    clippy::cast_possible_wrap,
    reason = "`usize::MAX` is the all-ones word, which is `-1` as an `i64`"
)]
const IMMORTAL_REFCOUNT_I64: i64 = nvs_runtime::IMMORTAL_REFCOUNT as i64;

/// [`nvs_runtime::revoke::WIDENED`] as the `i64` immediate an object's inline
/// release compares against: an object's count at or above it has a flag or is
/// immortal, and its release calls the entry.
#[expect(
    clippy::cast_possible_wrap,
    reason = "the second bit from the top alone is a positive `i64`"
)]
const OBJECT_FLAGS_I64: i64 = nvs_runtime::revoke::WIDENED as i64;

// What `Emitter::emit_refcount`'s inline count update relies on. Each header
// keeps its count as its first word, one `usize` of 64 bits, so the update
// loads and stores an `I64` at the published offset. A string's or an object's
// count of `IMMORTAL_REFCOUNT` is never written, and that is the all-ones
// word. An object's two flags are the top two bits, so the immortal word has
// them too, and one bound sends all three to the entry. A change to any of
// these fails the build here.
const _: () = {
    assert!(nvs_runtime::REFCOUNT_OFFSET == 0);
    assert!(nvs_runtime::OBJ_REFCOUNT_OFFSET == 0);
    assert!(nvs_runtime::ARRAY_REFCOUNT_OFFSET == 0);
    assert!(std::mem::size_of::<usize>() == 8);
    assert!(nvs_runtime::IMMORTAL_REFCOUNT == usize::MAX);
    assert!(IMMORTAL_REFCOUNT_I64 == -1);
    assert!(nvs_runtime::revoke::REVOKED == 1 << 63);
    assert!(OBJECT_FLAGS_I64 == 1 << 62);
};

/// The blob `nvs_runtime::source` reads for one site, written from its parts.
fn site_bytes(site: &nvs_ir::ir::Site) -> Vec<u8> {
    nvs_runtime::source::encode_parts(&site.part.file, site.line(), site.part.member.as_deref())
}

/// Whether the code of `function` reads `site`'s line from its loader: under the call table,
/// for a site of the function's own part (its first site's). Such a line is the function's base
/// line, which the loader gives as [`crate::line_symbol`]'s value, plus the site's offset. Every
/// other site's line is baked into the code, and the IR digest covers it.
pub(crate) fn line_is_placed(
    through_table: bool,
    function: &nvs_ir::Function,
    site: &nvs_ir::ir::Site,
) -> bool {
    through_table
        && function
            .sites()
            .next()
            .is_some_and(|first| *first.part == *site.part)
}

/// Memory flags for a load or store this frame fully controls — a stack slot
/// it just allocated, or the `out` pointer its caller promised is writable.
fn trusted() -> MemFlagsData {
    MemFlagsData::trusted()
}

/// Memory flags for reading [`nvs_runtime::Ctx`]'s hot words, and the safepoint
/// word one of them is the address of.
///
/// Deliberately *not* [`MemFlagsData::trusted`]: `trusted` asserts nothing about
/// aliasing today, but the safepoint word is written from outside the running
/// frame (a CPU-limit watchdog, a cancellation), so the load must stay a real
/// load rather than becoming something Cranelift may prove redundant. Marking
/// it `readonly` — which is what a future "this is immutable" annotation would
/// mean — would be exactly wrong.
fn ctx_word() -> MemFlagsData {
    MemFlagsData::new().with_notrap()
}

/// The unit's data objects defined so far: the counter that keeps their names
/// unique, and every immortal string by its bytes.
///
/// The map is what lets two identical string literals in one unit share one
/// data object, so a unit that writes `"id"` in forty places holds it once.
/// It is compile-time memory, one entry per distinct literal in the unit, and
/// is dropped with the unit builder. The object is read-only and its refcount
/// is pinned, so nothing can tell two sites that share it apart.
#[derive(Default)]
pub(crate) struct Literals {
    count: usize,
    strings: FxHashMap<Box<[u8]>, DataId>,
    /// Set only by [`crate::function_code_hashes`]: each data object defined,
    /// as its name and its description, in the order they are defined.
    pub(crate) record: Option<Vec<String>>,
    /// The `count` at the start of the function being hashed. A hashed name
    /// counts from it, so a function hashes alike wherever it is compiled.
    base: usize,
    /// Set only when the unit keys its functions ([`crate::function_keys`]):
    /// each data object defined so far, by id, to the digest of its contents
    /// with every target it relocates against named by its own digest or
    /// symbol. A literal's name counts up through the unit, so a function's
    /// key names a literal by this digest, never by its name. Compile-time
    /// memory, one entry per data object the unit defines.
    pub(crate) digests: Option<FxHashMap<DataId, [u8; 32]>>,
    /// Set only by [`crate::compile_pieces`], with [`Self::digests`]: each
    /// data object defined so far as a position-free piece. Compile-time
    /// memory, one copy of each literal's contents.
    pub(crate) pieces: Option<Vec<crate::pieces::LiteralPiece>>,
}

impl Literals {
    /// Starts a function [`crate::function_code_hashes`] hashes: its data
    /// objects are named from 0, and no string an earlier function defined is
    /// shared with it, so each one it uses is defined and recorded again.
    pub(crate) fn restart(&mut self) {
        self.base = self.count;
        self.strings.clear();
    }

    /// `name` as a hash reads it: a literal's number relative to [`Self::base`].
    pub(crate) fn hashed_name(&self, name: &str) -> String {
        name.strip_prefix(LITERAL_PREFIX)
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| n.checked_sub(self.base))
            .map_or_else(|| name.to_owned(), |n| format!("{LITERAL_PREFIX}{n}"))
    }

    /// `desc` as a hash reads it: every target by its name, never by the index
    /// a module gave it, since that depends on what the module declared first.
    fn describe(&self, desc: &DataDescription, module: &dyn Module) -> String {
        let declarations = module.declarations();
        let target = |target: &cranelift_module::ModuleRelocTarget| match target {
            cranelift_module::ModuleRelocTarget::User { namespace, index } => {
                let name = match namespace {
                    0 => declarations
                        .get_function_decl(cranelift_module::FuncId::from_u32(*index))
                        .name
                        .clone(),
                    1 => declarations
                        .get_data_decl(DataId::from_u32(*index))
                        .name
                        .clone(),
                    _ => None,
                };
                name.map_or_else(|| format!("{target:?}"), |name| self.hashed_name(&name))
            }
            other => format!("{other:?}"),
        };
        let functions: Vec<String> = desc.function_decls.values().map(target).collect();
        let data: Vec<String> = desc.data_decls.values().map(target).collect();
        Self::describe_with(desc, &functions, &data)
    }

    /// The digest of `desc` as a function's key reads it: every data target
    /// a literal by its own digest and anything else by its symbol, and every
    /// function target by its symbol. Two literals with the same contents get
    /// the same digest wherever the unit defines them.
    fn digest(&self, desc: &DataDescription, module: &dyn Module) -> [u8; 32] {
        let declarations = module.declarations();
        let functions: Vec<String> = desc
            .function_decls
            .values()
            .map(|target| match target {
                cranelift_module::ModuleRelocTarget::User {
                    namespace: 0,
                    index,
                } => declarations
                    .get_function_decl(FuncId::from_u32(*index))
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("{target:?}")),
                other => format!("{other:?}"),
            })
            .collect();
        let data: Vec<String> = desc
            .data_decls
            .values()
            .map(|target| self.data_key_name(target, module))
            .collect();
        *blake3::hash(Self::describe_with(desc, &functions, &data).as_bytes()).as_bytes()
    }

    /// `target`, a data object, as a function's key names it: a literal this
    /// unit defined by the hex of its digest, and any other object by its
    /// symbol, which does not depend on where it is declared.
    pub(crate) fn data_key_name(
        &self,
        target: &cranelift_module::ModuleRelocTarget,
        module: &dyn Module,
    ) -> String {
        let cranelift_module::ModuleRelocTarget::User {
            namespace: 1,
            index,
        } = target
        else {
            return format!("{target:?}");
        };
        let id = DataId::from_u32(*index);
        if let Some(digest) = self.digests.as_ref().and_then(|digests| digests.get(&id)) {
            return format!("literal {}", blake3::Hash::from(*digest).to_hex());
        }
        module
            .declarations()
            .get_data_decl(id)
            .name
            .clone()
            .unwrap_or_else(|| format!("{target:?}"))
    }

    /// The text [`Self::describe`] and [`Self::digest`] share, with each
    /// target already named.
    fn describe_with(desc: &DataDescription, functions: &[String], data: &[String]) -> String {
        format!(
            "{:?} functions {functions:?} data {data:?} at {:?} {:?} align {:?} section {:?} used {}",
            desc.init,
            desc.function_relocs,
            desc.data_relocs,
            desc.align,
            desc.custom_section,
            desc.used
        )
    }
}

/// The name of every literal data object, before its number.
const LITERAL_PREFIX: &str = "nvs_bytes_";

/// Every `static` property's slot, by declaring class and then by name. Two maps, so a lookup
/// by `&str` copies no string ([`static_slot_in`]).
pub(crate) type Statics = FxHashMap<String, FxHashMap<String, u32>>;

/// The slot of the static property `class::$name` in `statics`, if the unit declares it.
pub(crate) fn static_slot_in(statics: &Statics, class: &str, name: &str) -> Option<u32> {
    statics.get(class)?.get(name).copied()
}

/// Everything about the compilation *unit* that emitting one function needs:
/// the runtime signatures, the unit's own function and class tables, and the
/// unit's [`Literals`].
///
/// Bundled rather than passed one by one because every field has the same
/// lifetime and the same "read this, don't rebuild it" role — and because
/// a parameter list that long stops being readable.
pub(crate) struct UnitTables<'a> {
    pub sigs: &'a Signatures,
    /// Every function the unit has declared, by Novis name. Without the call table it is
    /// every function, declared before any body is emitted
    /// ([`crate::UnitBuilder::compile_all`]). With it, a call needs no id, and only the
    /// emitted functions are declared.
    pub functions: &'a FxHashMap<String, FuncId>,
    /// Every function the program has, by Novis name, to its index in the program.
    pub names: &'a FxHashMap<std::sync::Arc<str>, usize>,
    /// Every class the unit declares — see [`crate::Classes`].
    pub classes: &'a Classes,
    /// Every `static` property the unit declares, by `(declaring class, name)`
    /// — see [`crate::UnitBuilder::statics`].
    pub statics: &'a Statics,
    /// Every constant array the program reads, by slot — see [`crate::constants`].
    pub constants: &'a crate::constants::ConstantSlots,
    /// See [`Literals`].
    pub literals: &'a mut Literals,
    /// Where each read of the three tables above goes, with its answer, when the
    /// unit keeps a [`crate::pieces::Record`] per function. `None` records nothing.
    pub reads: Option<&'a mut Vec<Read>>,
    /// Whether the code reaches every function, descriptor, wire contract and base number
    /// through the program version's call table ([`crate::compile_pieces_placed`]).
    pub through_table: bool,
}

/// The unit's declarations as one function's emit reads them: its functions, its
/// classes and its statics. With `reads`, each read and its answer is kept, each
/// once, so the next compile can ask the same questions in place of the emit
/// ([`crate::pieces::Record`]).
///
/// **What it spends:** with `reads`, one entry per distinct read, for the length
/// of one function's emit. Without it, nothing.
pub(crate) struct Reading<'a> {
    functions: &'a FxHashMap<String, FuncId>,
    names: &'a FxHashMap<std::sync::Arc<str>, usize>,
    classes: &'a Classes,
    statics: &'a Statics,
    constants: &'a crate::constants::ConstantSlots,
    reads: Option<std::cell::RefCell<(Vec<Read>, FxHashSet<Read>)>>,
}

impl<'a> Reading<'a> {
    /// The tables, recording each read when `record` is set.
    pub(crate) fn new(
        functions: &'a FxHashMap<String, FuncId>,
        names: &'a FxHashMap<std::sync::Arc<str>, usize>,
        classes: &'a Classes,
        statics: &'a Statics,
        constants: &'a crate::constants::ConstantSlots,
        record: bool,
    ) -> Self {
        Self {
            functions,
            names,
            classes,
            statics,
            constants,
            reads: record.then(Default::default),
        }
    }

    /// Keeps `read`, once.
    fn note(&self, read: impl FnOnce() -> Read) {
        if let Some(reads) = &self.reads {
            let (list, seen) = &mut *reads.borrow_mut();
            let read = read();
            if seen.insert(read.clone()) {
                list.push(read);
            }
        }
    }

    /// Every read kept, in the order first made.
    fn into_reads(self) -> Vec<Read> {
        self.reads
            .map(|reads| reads.into_inner().0)
            .unwrap_or_default()
    }

    /// Whether `read` gets the same answer from these tables now.
    pub(crate) fn holds(&self, read: &Read) -> bool {
        match read {
            Read::Slot { class, field, slot } => self.classes.slot(class, field) == *slot,
            Read::Desc { class, declared } => self.classes.desc(class).is_some() == *declared,
            Read::ShapeCodec { key, defined } => self.classes.defines_shape_codec(key) == *defined,
            Read::Conforming { base, classes } => self
                .classes
                .conforming_to(base)
                .iter()
                .map(|(label, _)| label)
                .eq(classes.iter()),
            Read::Static { class, name, slot } => {
                static_slot_in(self.statics, class, name) == *slot
            }
            Read::ConstArray { key, slot } => self.constants.slot(key) == *slot,
            Read::Function { name, declared } => {
                self.names.contains_key(name.as_str()) == *declared
            }
        }
    }

    /// [`Classes::slot`], kept.
    fn slot(&self, class: &str, field: &str) -> Option<usize> {
        let slot = self.classes.slot(class, field);
        self.note(|| Read::Slot {
            class: class.to_owned(),
            field: field.to_owned(),
            slot,
        });
        slot
    }

    /// [`Classes::desc`], kept as whether it is declared.
    fn desc(&self, class: &str) -> Option<*const nvs_runtime::ClassDesc> {
        let desc = self.classes.desc(class);
        self.note(|| Read::Desc {
            class: class.to_owned(),
            declared: desc.is_some(),
        });
        desc
    }

    /// [`Classes::defines_shape_codec`], kept.
    fn defines_shape_codec(&self, key: &str) -> bool {
        let defined = self.classes.defines_shape_codec(key);
        self.note(|| Read::ShapeCodec {
            key: key.to_owned(),
            defined,
        });
        defined
    }

    /// [`Classes::conforming_to`], kept as the labels.
    fn conforming_to(&self, base: &str) -> &'a [(String, *const nvs_runtime::ClassDesc)] {
        let classes = self.classes.conforming_to(base);
        self.note(|| Read::Conforming {
            base: base.to_owned(),
            classes: classes.iter().map(|(label, _)| label.clone()).collect(),
        });
        classes
    }

    /// The slot of the static property `class::$name`, kept.
    fn static_slot(&self, class: &str, name: &str) -> Option<u32> {
        let slot = static_slot_in(self.statics, class, name);
        self.note(|| Read::Static {
            class: class.to_owned(),
            name: name.to_owned(),
            slot,
        });
        slot
    }

    /// The slot of the constant array `recipe`, kept under its key.
    fn constant_slot(&self, recipe: &nvs_runtime::FieldDefault) -> Option<u32> {
        let key = crate::constants::key(recipe);
        let slot = self.constants.slot(&key);
        self.note(|| Read::ConstArray { key, slot });
        slot
    }

    /// The id of the unit's function `name`, kept as whether the program has it.
    fn function(&self, name: &str) -> Option<FuncId> {
        let id = self.functions.get(name).copied();
        self.note(|| Read::Function {
            name: name.to_owned(),
            declared: self.names.contains_key(name),
        });
        id
    }

    /// Whether the program has the function `name`, kept as a read.
    fn has_function(&self, name: &str) -> bool {
        let declared = self.names.contains_key(name);
        self.note(|| Read::Function {
            name: name.to_owned(),
            declared,
        });
        declared
    }
}

/// One of the four program-wide numbers a function's code adds its own local
/// numbers to. The code never carries the number itself: it relocates against
/// [`base_symbol`]'s name for the function, and whoever links the code
/// resolves that symbol to the number (`crate::Base`). So a function's bytes
/// do not depend on where it sits in the program, and its key does not
/// either.
///
/// A relocation is the choice because it costs nothing on the request path.
/// The local number is the relocation's addend, so a use is one
/// `symbol_value`: the same one instruction as the constant it replaces on
/// x86-64, and a load from the literal pool on aarch64. A table of bases per
/// function would add a load and an add to every use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum BaseKind {
    /// The program-wide number of the function's first statement, which every
    /// coverage probe and stop site adds its own `StmtId` to — see
    /// `nvs_ir::Program::stmt_spans`.
    Stmt,
    /// The program-wide number of the function's first conditional edge,
    /// which every branch probe adds its own `EdgeId` to — see
    /// `nvs_ir::Program::edge_spans`.
    Edge,
    /// The count of query sites in every function before this one, so the
    /// function's first site is number `base + 1` — see
    /// `nvs_ir::Program::query_sites`.
    Query,
    /// The function's index in `nvs_ir::Program::functions`, which its frame
    /// record carries under the debug switch.
    Index,
    /// The count of counted copy sites in every function before this one, so
    /// the function's first site is number `base + 1` — see
    /// `nvs_ir::Program::copy_site_rows`.
    Copy,
}

impl BaseKind {
    pub(crate) const ALL: [Self; 5] =
        [Self::Stmt, Self::Edge, Self::Query, Self::Index, Self::Copy];

    pub(crate) fn prefix(self) -> &'static str {
        match self {
            Self::Stmt => "nvs_base_stmt_",
            Self::Edge => "nvs_base_edge_",
            Self::Query => "nvs_base_query_",
            Self::Index => "nvs_base_index_",
            Self::Copy => "nvs_base_copy_",
        }
    }
}

/// The symbol `function`'s `kind` base relocates against. It names the
/// function by its Novis name, which is unique in a program and does not
/// depend on the function's place in it.
pub(crate) fn base_symbol(kind: BaseKind, function: &str) -> String {
    crate::mangled(kind.prefix(), function)
}

/// A global value whose address is `function`'s `kind` base plus `offset`,
/// which a `symbol_value` turns into the number.
fn base_global(
    func: &mut codegen::ir::Function,
    module: &mut dyn Module,
    function: &str,
    kind: BaseKind,
    offset: i64,
) -> Result<codegen::ir::GlobalValue, CodegenError> {
    let data = module
        .declare_data(&base_symbol(kind, function), Linkage::Import, false, false)
        .map_err(|source| CodegenError::Cranelift {
            function: function.to_owned(),
            source: Box::new(source),
        })?;
    let global = module.declare_data_in_func(data, func);
    clear_colocated(func, global);
    if let codegen::ir::GlobalValueData::Symbol { offset: at, .. } = &mut func.global_values[global]
    {
        *at = codegen::ir::immediates::Imm64::new(offset);
    }
    Ok(global)
}

/// The rank of each query site in `f`: its place in
/// [`Function::query_sites`] plus one, because the zero id names no site
/// (`rule:observability/a-query-span-names-its-call-site`). The program-wide
/// id is the function's [`BaseKind::Query`] base plus the rank. Keyed by the
/// value the instruction defines, so the arm that emits it is one lookup.
fn query_ranks(f: &Function) -> Result<FxHashMap<u32, i64>, CodegenError> {
    let mut ranks = FxHashMap::default();
    for (rank, (result, _)) in (1_i64..).zip(f.query_sites()) {
        let result = result.ok_or_else(|| internal("a query site that defines no value"))?;
        ranks.insert(result.index(), rank);
    }
    Ok(ranks)
}

/// The rank of each counted copy site in `f`: its place in
/// [`Function::copy_sites`] plus one. The id compiled code passes is the
/// function's [`BaseKind::Copy`] base plus the rank. Keyed by the site's row
/// id, which the instruction carries.
fn copy_ranks(f: &Function) -> FxHashMap<u32, i64> {
    (1_i64..)
        .zip(f.copy_sites())
        .map(|(rank, site)| (site, rank))
        .collect()
}

/// Emits `f` into `ctx.func`, which the caller has already given the ABI
/// signature.
pub(crate) fn emit_function(
    module: &mut dyn Module,
    ctx: &mut codegen::Context,
    fn_ctx: &mut FunctionBuilderContext,
    tables: UnitTables<'_>,
    f: &Function,
) -> Result<(), CodegenError> {
    let UnitTables {
        sigs,
        functions,
        names,
        classes,
        statics,
        constants,
        literals,
        reads,
        through_table,
    } = tables;
    let classes = Reading::new(
        functions,
        names,
        classes,
        statics,
        constants,
        reads.is_some(),
    );
    let target_config = module.target_config();
    let mut b = FunctionBuilder::new(&mut ctx.func, fn_ctx);

    // A dedicated Cranelift entry block carrying the ABI parameters, jumping
    // straight into the IR's own entry block. Keeping the two separate means
    // the IR entry block is translated exactly like every other block, with no
    // special case for "this one also has the function's parameters".
    let abi_entry = b.create_block();
    b.append_block_params_for_function_params(abi_entry);
    b.switch_to_block(abi_entry);
    let ctx_p = b.block_params(abi_entry)[0];
    let args_p = b.block_params(abi_entry)[1];
    let out_p = b.block_params(abi_entry)[2];

    // The safepoint word lives outside `Ctx` so a thread that does not own the
    // request can write it, and the hot slot holds its address
    // (`nvs_runtime::Ctx`'s field doc). That address is fixed for the life of
    // the context, so it is bound here rather than re-loaded at every poll:
    // this block dominates every block below it, so a loop back edge is left
    // holding the one load of the word it always had.
    let safepoint_offset = i32::try_from(SAFEPOINT_OFFSET)
        .map_err(|_| internal("the safepoint handle sits past a 2 GiB offset"))?;
    let safepoint_p = b
        .ins()
        .load(types::I64, ctx_word(), ctx_p, safepoint_offset);

    // Under the debug switch, one area of sixteen-byte `Value`s, one per
    // entry of the function's slot table. Without it the function has no
    // table, and nothing here is emitted.
    let debug_area = match f.debug_slots.as_deref() {
        None | Some([]) => None,
        Some(slots) => {
            let size = u32::try_from(slots.len())
                .ok()
                .and_then(|count| count.checked_mul(VALUE_SIZE.cast_unsigned()))
                .ok_or_else(|| internal("a debug slot area past 4 GiB"))?;
            Some(b.create_sized_stack_slot(StackSlotData::new(
                StackSlotKind::ExplicitSlot,
                size,
                VALUE_ALIGN_SHIFT,
            )))
        }
    };
    // Under the debug switch, the frame record, linked before anything can
    // return. Every return unlinks it again — see [`Emitter::emit_return`].
    let debug_frame = match f.debug_slots.as_deref() {
        None => None,
        Some(slots) => Some(link_frame_record(
            &mut b,
            module,
            ctx_p,
            debug_area.map(|area| (area, slots.len())),
            &f.name,
        )?),
    };

    // One walk, used twice: which blocks exist at all, and the order they are
    // filled in — see [`reachable_in_reverse_postorder`] for both reasons.
    let order = reachable_in_reverse_postorder(f);
    let mut blocks = FxHashMap::default();
    let mut phi_counts = FxHashMap::default();
    for &index in &order {
        let block = &f.blocks[index];
        let clif = b.create_block();
        let phis = leading_phis(block)?;
        for inst in &block.insts[..phis] {
            let ty = inst
                .ty
                .ok_or_else(|| internal("a phi with no representation type"))?;
            let clif_ty = clif_ty(ty).ok_or_else(|| internal("a phi of representation `void`"))?;
            b.append_block_param(clif, clif_ty);
        }
        // A landing block is entered carrying the status that sent control
        // there — from a call site's own compare-and-branch, or as the
        // constant `THROWN` from a `Terminator::Throw`. It is a block
        // parameter rather than a re-read of anything, because the two entry
        // paths have nothing in common to re-read.
        if is_landing(block) {
            if phis > 0 {
                return Err(internal("a landing block with phis"));
            }
            b.append_block_param(clif, types::I32);
        }
        blocks.insert(block.id.index(), clif);
        phi_counts.insert(block.id.index(), phis);
    }

    let ir_entry = *blocks
        .get(&f.entry.index())
        .ok_or_else(|| internal("the entry block is not among the function's blocks"))?;
    b.ins().jump(ir_entry, &[]);

    let mut emitter = Emitter {
        b,
        module,
        sigs,
        classes,
        literals,
        query_ranks: query_ranks(f)?,
        copy_ranks: copy_ranks(f),
        base_globals: FxHashMap::default(),
        f,
        values: FxHashMap::default(),
        blocks,
        phi_counts,
        frefs: FxHashMap::default(),
        callee_refs: FxHashMap::default(),
        desc_globals: FxHashMap::default(),
        codec_globals: FxHashMap::default(),
        through_table,
        slot_globals: FxHashMap::default(),
        ctx_p,
        args_p,
        out_p,
        safepoint_p,
        debug_area,
        debug_frame,
        debug_site: 0,
        landing_status: None,
        order,
        stack_check_pending: !is_leaf(f),
        immortal_literals: FxHashSet::default(),
        lend_hold: false,
    };
    emitter.emit_blocks()?;
    emitter.b.seal_all_blocks();
    emitter.b.finalize(target_config);
    if let Some(out) = reads {
        *out = emitter.classes.into_reads();
    }
    Ok(())
}

/// A function's frame record under the debug switch
/// (`rule:testing/a-debugged-program-is-compiled-with-a-debug-switch`), and the
/// values its stop sites read.
struct DebugFrame {
    /// The stack slot of the `nvs_runtime::FrameRecord`.
    record: codegen::ir::StackSlot,
    /// The address of this function's first statement's byte in the unit's
    /// `nvs_runtime::SiteTable`, bound once in the ABI entry block like
    /// `safepoint_p`.
    sites_p: Value,
    /// [`DEBUG_FRAMES_OFFSET`], as the offset an instruction takes.
    head: i32,
    /// [`FRAME_CALLER_OFFSET`], likewise.
    caller: i32,
    /// [`FRAME_SITE_OFFSET`], likewise.
    site: i32,
}

/// A layout constant of the runtime, as the offset an instruction takes.
/// Clears `colocated` on a `Symbol` global, for the reason
/// [`Emitter::callee_ref`] gives in full: `cranelift-module` derives the flag
/// from `linkage.is_final()`, and a colocated symbol lowers to a 32-bit
/// PC-relative address that is correct only while the referrer and the
/// referent sit within ±2 GiB. `cranelift-jit` allocates code and data
/// separately, so nothing guarantees that, and the relocation then panics
/// *inside cranelift* with `TryFromIntError(PosOverflow)` where no
/// diagnostic of ours can reach. Cleared, the address is materialized
/// absolutely and has no range at all.
///
/// Only a symbol this unit *defines* is ever colocated — an `Import` is
/// not final and arrives with the flag already clear — so this is a no-op
/// on the descriptor and debug-site paths and load-bearing on the literal one.
fn clear_colocated(func: &mut codegen::ir::Function, global: codegen::ir::GlobalValue) {
    if let codegen::ir::GlobalValueData::Symbol { colocated, .. } = &mut func.global_values[global]
    {
        *colocated = false;
    }
}

fn offset_i32(offset: usize) -> Result<i32, CodegenError> {
    i32::try_from(offset).map_err(|_| internal("a runtime layout offset past 2 GiB"))
}

/// Links a frame record to the task in the ABI entry block: the caller's
/// record, the slot base, the function's index and its first site are written
/// into a stack slot, and the context's head is set to it. The function's
/// first statement writes its own site before anything reads the record.
/// `name` is the function's Novis name, which its [`BaseKind`] symbols carry.
fn link_frame_record(
    b: &mut FunctionBuilder<'_>,
    module: &mut dyn Module,
    ctx_p: Value,
    area: Option<(codegen::ir::StackSlot, usize)>,
    name: &str,
) -> Result<DebugFrame, CodegenError> {
    let size =
        u32::try_from(FRAME_RECORD_SIZE).map_err(|_| internal("a frame record past 4 GiB"))?;
    // Eight-byte aligned, for the two pointers at its head.
    let record =
        b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, size, 3));
    let head = offset_i32(DEBUG_FRAMES_OFFSET)?;
    let caller = offset_i32(FRAME_CALLER_OFFSET)?;
    let site_offset = offset_i32(FRAME_SITE_OFFSET)?;

    let record_p = b.ins().stack_addr(types::I64, record, 0);
    let outer = b.ins().load(types::I64, ctx_word(), ctx_p, head);
    b.ins().store(ctx_word(), outer, record_p, caller);
    let (slots, count) = match area {
        Some((area, count)) => (
            b.ins().stack_addr(types::I64, area, 0),
            u32::try_from(count).map_err(|_| internal("a function with 2^32 debug slots"))?,
        ),
        None => (b.ins().iconst(types::I64, 0), 0),
    };
    // Every slot starts unset, because the entry safepoint can stop the call
    // before its first statement stores anything.
    let unset = b.ins().iconst(types::I64, i64::from(Tag::Unset as u8));
    let zero = b.ins().iconst(types::I64, 0);
    for slot in 0..count {
        let offset = i32::try_from(slot)
            .ok()
            .and_then(|slot| slot.checked_mul(VALUE_SIZE))
            .ok_or_else(|| internal("a debug slot past i32"))?;
        b.ins().store(
            trusted(),
            unset,
            slots,
            offset + offset_i32(NvsValue::TAG_OFFSET)?,
        );
        b.ins().store(
            trusted(),
            zero,
            slots,
            offset + offset_i32(NvsValue::BITS_OFFSET)?,
        );
    }
    b.ins()
        .store(ctx_word(), slots, record_p, offset_i32(FRAME_SLOTS_OFFSET)?);
    let count = b.ins().iconst(types::I32, i64::from(count));
    b.ins().store(
        ctx_word(),
        count,
        record_p,
        offset_i32(FRAME_SLOT_COUNT_OFFSET)?,
    );
    let index = base_global(b.func, module, name, BaseKind::Index, 0)?;
    let function = b.ins().symbol_value(types::I64, index);
    b.ins().istore32(
        ctx_word(),
        function,
        record_p,
        offset_i32(FRAME_FUNCTION_OFFSET)?,
    );
    let stmt = base_global(b.func, module, name, BaseKind::Stmt, 0)?;
    let first = b.ins().symbol_value(types::I64, stmt);
    b.ins().istore32(ctx_word(), first, record_p, site_offset);
    b.ins().store(ctx_word(), record_p, ctx_p, head);

    // An import, so it arrives with `colocated` clear. It goes through
    // [`clear_colocated`] all the same, like every data reference.
    let data = module
        .declare_data(crate::DEBUG_SITES_SYMBOL, Linkage::Import, true, false)
        .map_err(|source| CodegenError::Cranelift {
            function: "<debug sites>".to_owned(),
            source: Box::new(source),
        })?;
    let global = module.declare_data_in_func(data, b.func);
    clear_colocated(b.func, global);
    // The table's entry for this function's first statement, so a stop site
    // reads its byte at its own local number.
    let table = b.ins().symbol_value(types::I64, global);
    let sites_p = b.ins().iadd(table, first);
    Ok(DebugFrame {
        record,
        sites_p,
        head,
        caller,
        site: site_offset,
    })
}

/// How many instructions at the head of `block` are phis, rejecting a phi that
/// appears anywhere else — see this module's docs.
fn leading_phis(block: &BasicBlock) -> Result<usize, CodegenError> {
    let count = block
        .insts
        .iter()
        .take_while(|i| matches!(i.kind, InstKind::Phi { .. }))
        .count();
    if block.insts[count..]
        .iter()
        .any(|i| matches!(i.kind, InstKind::Phi { .. }))
    {
        return Err(internal(
            "a phi that is not part of its block's leading run",
        ));
    }
    Ok(count)
}

/// Whether `f` can be entered without growing the machine stack by more than
/// [`nvs_runtime::STACK_RESERVE`] — in which case
/// `rule:errors/on-limit` elides
/// its call-stack check, because whoever called it passed the compare with
/// that much stack still underneath.
///
/// Read as "does it transfer control anywhere that could recurse": a `Call`,
/// a virtual or dynamic one, a constructor, a runtime helper or a `Core`
/// member. A runtime helper and a `Core` member cannot recurse into Novis by
/// themselves, but a `Core` member taking a callable does, and telling those
/// apart would mean a table this pass has no reason to own — so the predicate
/// is deliberately the conservative one, and a function is a leaf only if it
/// calls *nothing*.
///
/// Cranelift decides the real frame size long after this runs, so a frame
/// bound is not available to check the reserve against directly. A function
/// that calls nothing has no `alloca`, no by-value aggregate and no spill set
/// that Novis's own lowering can make large — everything of unbounded size is on
/// the heap — which is what makes the syntactic test sufficient here.
fn is_leaf(f: &Function) -> bool {
    !f.blocks.iter().flat_map(|b| &b.insts).any(|inst| {
        matches!(
            inst.kind,
            InstKind::Call { .. }
                | InstKind::CallVirtual { .. }
                | InstKind::New { .. }
                | InstKind::NewDynamic { .. }
                | InstKind::HelperCall { .. }
                | InstKind::CoreCall { .. }
                | InstKind::ExtensionCall { .. }
        )
    })
}

/// Whether this block is one of `nvs_ir`'s landing blocks — the ones
/// [`nvs_ir::ir::Inst::on_error`] and [`Terminator::Throw`] branch to.
///
/// Read off the terminator rather than carried as a flag: only a landing
/// block ends in [`Terminator::Propagate`] or [`Terminator::Catch`], so the
/// terminator already is the marker.
fn is_landing(block: &BasicBlock) -> bool {
    matches!(
        block.term,
        Terminator::Propagate { .. } | Terminator::Catch { .. }
    )
}

/// An engine invariant this walk found broken, worded for whoever broke it.
///
/// [`CodegenError::Internal`] and never [`CodegenError::Unsupported`]: what
/// this reports is input no lowering builds, so it names no shape the language
/// refuses and belongs on no worklist. `crates/nvs-ir/tests/refusals.rs` is
/// the gate that reads the other constructor as the inventory.
pub(crate) fn internal(what: &str) -> CodegenError {
    CodegenError::Internal(format!("{what} (this is a bug in nvs-ir or nvs-codegen)"))
}

/// The blocks of `f` that codegen touches at all, in the order it walks them:
/// reverse postorder from [`Function::entry`], as indices into
/// [`Function::blocks`].
///
/// **Order.** [`Emitter::values`] is one flat map filled as blocks are
/// emitted, so a value has to be *defined* before the block using it is
/// reached — a stronger requirement than SSA's, which only asks that the
/// definition dominate the use. Reverse postorder turns one into the other: a
/// dominator always precedes what it dominates, so every non-loop-carried
/// value is in the map by the time it is read, and a loop-carried one arrives
/// through a block parameter rather than the map. `nvs-ir` numbers a block
/// when it *creates* one, which coincides with this order for straight-line
/// and loop code but not for
/// `rule:errors/propagation`'s landing blocks:
/// a nested `try`'s inner cleanup block is created *after* the outer one it
/// flows into, so the outer one reads a value the inner one defines.
///
/// **Reachability.** A block this walk never reaches is dropped rather than
/// emitted — no Cranelift block is created for it at all. `nvs-ir` lowers a
/// `try`'s landing block unconditionally, so a protected region whose body
/// turns out to contain nothing fallible leaves a whole dead cleanup chain
/// behind; emitting one would mean asking Cranelift to fill blocks nothing
/// branches to, and there is no order that satisfies the map for a region
/// with no entry.
fn reachable_in_reverse_postorder(f: &Function) -> Vec<usize> {
    let mut index_of: FxHashMap<u32, usize> = FxHashMap::default();
    for (index, block) in f.blocks.iter().enumerate() {
        index_of.insert(block.id.index(), index);
    }
    let Some(&entry) = index_of.get(&f.entry.index()) else {
        return Vec::new();
    };
    let mut seen = vec![false; f.blocks.len()];
    let mut postorder = Vec::with_capacity(f.blocks.len());
    // An explicit stack rather than recursion: a long straight-line function
    // is one deep chain of blocks, and this runs on the compiler's own stack.
    seen[entry] = true;
    let mut stack: Vec<(usize, usize)> = vec![(entry, 0)];
    while let Some((index, next)) = stack.pop() {
        let successors = f.blocks[index].successors();
        if next == successors.len() {
            postorder.push(index);
            continue;
        }
        stack.push((index, next + 1));
        if let Some(&child) = index_of.get(&successors[next].index())
            && !seen[child]
        {
            seen[child] = true;
            stack.push((child, 0));
        }
    }
    postorder.reverse();
    postorder
}

struct Emitter<'a, 'f> {
    b: FunctionBuilder<'f>,
    /// Whichever `Module` is finalizing this unit — see the module docs for
    /// why the walk never names a concrete one.
    module: &'a mut dyn Module,
    sigs: &'a Signatures,
    /// Every function, class and `static` property the unit declares, as this
    /// function's emit reads them — see [`Reading`]. The function table is
    /// complete before any body is emitted ([`crate::UnitBuilder::compile_all`]).
    classes: Reading<'a>,
    literals: &'a mut Literals,
    /// The rank of each [`InstKind::QuerySiteConst`] that names a site, keyed
    /// by the value it defines — see [`query_ranks`].
    query_ranks: FxHashMap<u32, i64>,
    /// The rank of each counted copy site, keyed by its row id — see
    /// [`copy_ranks`].
    copy_ranks: FxHashMap<u32, i64>,
    /// The same cache as `desc_globals`, for the [`BaseKind`] symbols plus
    /// each offset this function relocates against — see
    /// [`Self::base_value`].
    base_globals: FxHashMap<(BaseKind, i64), codegen::ir::GlobalValue>,
    f: &'a Function,
    /// Every SSA value defined so far, with the representation it was defined
    /// at — the IR carries that on the defining instruction, and an operand
    /// needs it back to pick an instruction (`sdiv` vs `udiv` vs `fdiv`).
    values: FxHashMap<u32, (Value, Ty)>,
    blocks: FxHashMap<u32, Block>,
    phi_counts: FxHashMap<u32, usize>,
    frefs: FxHashMap<&'static str, codegen::ir::FuncRef>,
    /// The same cache as `frefs`, for the unit's *own* functions.
    callee_refs: FxHashMap<String, codegen::ir::FuncRef>,
    /// The same cache again, for the class descriptors this function
    /// relocates against — see [`Self::class_desc_value`]. A `GlobalValue` is
    /// a declaration rather than a definition, so unlike the `Value` a
    /// `symbol_value` produces it is valid in every block and can be cached.
    desc_globals: FxHashMap<String, codegen::ir::GlobalValue>,
    /// And the same again for the inline-shape wire contracts it relocates
    /// against — see [`Self::shape_codec_value`]. A separate map because the
    /// two families are keyed differently: a class by its label, a contract by
    /// the key `nvs_ir::ir::ShapeCodec` carries.
    codec_globals: FxHashMap<String, codegen::ir::GlobalValue>,
    /// Whether every function, descriptor, wire contract and base number is reached through
    /// the program version's call table — see [`Self::table_value`].
    through_table: bool,
    /// The same cache as `desc_globals`, for the table slot symbols this function relocates
    /// against, by the slot symbol's name.
    slot_globals: FxHashMap<String, codegen::ir::GlobalValue>,
    ctx_p: Value,
    args_p: Value,
    out_p: Value,
    /// The address of the safepoint word, loaded out of `ctx_p` once in the ABI
    /// entry block — see [`Emitter::emit_safepoint`].
    safepoint_p: Value,
    /// Under the debug switch, the stack slot holding the function's variable
    /// slots, and `None` without it or for a function with no variables — see
    /// [`Emitter::emit_debug_locals`].
    debug_area: Option<codegen::ir::StackSlot>,
    /// Under the debug switch, the function's frame record, and `None` without
    /// it — see [`link_frame_record`].
    debug_frame: Option<DebugFrame>,
    /// The function-local number of the statement marker emitted last, which
    /// the stop site after it carries.
    debug_site: u32,
    /// The status parameter of the landing block currently being emitted, or
    /// `None` for an ordinary block — see [`is_landing`].
    landing_status: Option<Value>,
    /// Which of `f`'s blocks to emit, in the order to emit them —
    /// [`reachable_in_reverse_postorder`], computed once before any Cranelift
    /// block was created and reused here so the two cannot disagree.
    order: Vec<usize>,
    /// Whether this function still owes the call-stack compare
    /// [`Self::emit_stack_check`] emits — see [`is_leaf`], and
    /// [`Self::emit_safepoint`] for why taking it at the first poll lands it
    /// at function entry.
    stack_check_pending: bool,
    /// Every value an immortal literal defines, by its IR index — see
    /// [`nvs_ir::ir::InstKind::is_immortal_literal`]. A `Retain` or `Release`
    /// of one of these emits nothing. **What it spends:** one set entry per
    /// literal while compiling, and nothing at run time.
    immortal_literals: FxHashSet<u32>,
    /// Whether an [`InstKind::LendHold`] waits for its call, the next
    /// instruction ([`Self::begin_lend_hold`]).
    lend_hold: bool,
}

impl Emitter<'_, '_> {
    fn emit_blocks(&mut self) -> Result<(), CodegenError> {
        for index in std::mem::take(&mut self.order) {
            let block = &self.f.blocks[index];
            let start = self.block(block.id)?;
            self.b.switch_to_block(start);

            let phis = *self
                .phi_counts
                .get(&block.id.index())
                .ok_or_else(|| internal("a block with no recorded phi count"))?;
            for (index, inst) in block.insts[..phis].iter().enumerate() {
                let result = inst
                    .result
                    .ok_or_else(|| internal("a phi defining no value"))?;
                let ty = inst
                    .ty
                    .ok_or_else(|| internal("a phi with no representation type"))?;
                let param = self.b.block_params(start)[index];
                self.values.insert(result.index(), (param, ty));
            }

            self.landing_status =
                if is_landing(block) {
                    Some(*self.b.block_params(start).get(phis).ok_or_else(|| {
                        internal("a landing block with no status parameter appended")
                    })?)
                } else {
                    None
                };
            self.emit_debug_throw()?;

            let mut cur = start;
            for inst in &block.insts[phis..] {
                let held = self.lend_hold;
                cur = self.emit_inst(cur, inst)?;
                // `nvs_ir::debug_ends` may put a debugger's marker in between.
                if held && self.lend_hold && !matches!(inst.kind, InstKind::DebugUnset(..)) {
                    return Err(internal("a lend's hold with no call after it"));
                }
            }
            if self.lend_hold {
                return Err(internal("a lend's hold at the end of a block"));
            }
            self.emit_terminator(cur, block)?;
        }
        Ok(())
    }

    fn block(&self, id: BlockId) -> Result<Block, CodegenError> {
        self.blocks
            .get(&id.index())
            .copied()
            .ok_or_else(|| internal("a jump to a block that does not exist"))
    }

    fn value(&self, id: ValueId) -> Result<(Value, Ty), CodegenError> {
        self.values
            .get(&id.index())
            .copied()
            .ok_or_else(|| internal("an operand used before it is defined"))
    }

    fn define(&mut self, inst: &Inst, value: Value) -> Result<(), CodegenError> {
        let result = inst
            .result
            .ok_or_else(|| internal("an instruction produced a value the IR did not name"))?;
        let ty = inst
            .ty
            .ok_or_else(|| internal("a value-defining instruction with no representation"))?;
        self.values.insert(result.index(), (value, ty));
        if inst.kind.is_immortal_literal() {
            self.immortal_literals.insert(result.index());
        }
        Ok(())
    }

    // -- instructions -------------------------------------------------------

    fn emit_inst(&mut self, cur: Block, inst: &Inst) -> Result<Block, CodegenError> {
        match &inst.kind {
            InstKind::StmtMarker(stmt) => {
                self.debug_site = stmt.index();
                return self.emit_stmt_probe(cur, stmt.index());
            }
            InstKind::DebugLocals(stores) => return self.emit_debug_locals(stores, inst.on_error),
            InstKind::DebugUnset(slots) => self.emit_debug_unset(slots)?,
            InstKind::Safepoint => return self.emit_safepoint(cur, inst.on_error),
            InstKind::DeprecationCheck { message, at } => {
                return self.emit_deprecation_check(message, at, inst.on_error);
            }
            InstKind::CheckRevoked { object, site } => {
                return self.emit_check_revoked(*object, *site, inst.on_error);
            }
            InstKind::MutantOn(k) => {
                let v = self.emit_mutant_on(*k)?;
                self.define(inst, v)?;
            }
            InstKind::ConstBool(v) => {
                let v = self.b.ins().iconst(types::I8, i64::from(*v));
                self.define(inst, v)?;
            }
            InstKind::ConstInt(v) => {
                let v = self.b.ins().iconst(types::I64, *v);
                self.define(inst, v)?;
            }
            InstKind::ConstUint(v) => {
                let v = self.b.ins().iconst(types::I64, v.cast_signed());
                self.define(inst, v)?;
            }
            InstKind::ConstFloat(v) => {
                let v = self.b.ins().f64const(*v);
                self.define(inst, v)?;
            }
            // `rule:types/numeric-literal-placement`'s literal, folded to its sixteen-byte image. This
            // is the one place `nvs_ir`'s three-part constant and
            // `nvs_runtime::decimal`'s bit layout meet — the IR carries the
            // parts because it does not depend on the runtime, and this crate
            // depends on both.
            InstKind::ConstDecimal {
                negative,
                mantissa,
                scale,
            } => {
                let value = NvsDecimal::new(*negative, *mantissa, *scale).ok_or_else(|| {
                    internal("a `decimal` constant outside `rule:types/decimal`'s range")
                })?;
                let bits = value.to_bits();
                let word = |bits: u128| -> Result<i64, CodegenError> {
                    Ok(u64::try_from(bits & u128::from(u64::MAX))
                        .map_err(|_| internal("a `decimal` word past u64"))?
                        .cast_signed())
                };
                let (low, high) = (word(bits)?, word(bits >> 64)?);
                let low = self.b.ins().iconst(types::I64, low);
                let high = self.b.ins().iconst(types::I64, high);
                let value = self.join_tagged(low, high);
                self.define(inst, value)?;
            }
            // `null` is a zero payload under a `Tag::Null` tag byte, and the
            // tag comes from `Ty::Null` at whatever slot this value is stored
            // into — so the value itself is just the zero.
            InstKind::ConstNull => {
                let v = self.b.ins().iconst(types::I64, 0);
                self.define(inst, v)?;
            }
            // The never-written marker is the whole of its own tag, so it is
            // built here rather than left to the slot it is stored into: a
            // `Ty::Tagged` value carries its tag with it, and the payload is
            // zero. Nothing is retained — `Tag::Unset` is not refcounted.
            InstKind::ConstUnset => {
                let tag = self.b.ins().iconst(types::I64, i64::from(Tag::Unset as u8));
                let bits = self.b.ins().iconst(types::I64, 0);
                let value = self.join_tagged(tag, bits);
                self.define(inst, value)?;
            }
            // `rule:core-classes/html-template`'s folded literal: a whole
            // `Core\Html\Markup` in the data section, which costs the one
            // address a string literal costs and no call at all.
            InstKind::ConstMarkup(text) => {
                let value = self.emit_const_markup(text.as_bytes())?;
                self.define(inst, value)?;
            }
            // `rule:types/duration`'s written duration: a whole
            // `Core\Time\Duration` in the data section, on the same terms.
            InstKind::ConstDuration(nanos) => {
                let value = self.emit_const_duration(*nanos)?;
                self.define(inst, value)?;
            }
            // A written zone: a whole `Core\Time\Zone` in the data section,
            // whose slot is the zone id as an immortal string.
            InstKind::ConstZone(id) => {
                let value = self.emit_const_zone(id.as_bytes())?;
                self.define(inst, value)?;
            }
            InstKind::ConstStr(text) => {
                let (value, next) = self.emit_const_str(cur, text.as_bytes())?;
                self.define(inst, value)?;
                return Ok(next);
            }
            // The same emission as `ConstStr`, and deliberately not a second
            // one: a `bytes` is a `string`'s allocation minus the UTF-8
            // promise, so the only thing that differs is the `Ty` this
            // instruction carries — which is what decides the tag a boxed
            // value gets (`crate::ty::tag_of`).
            InstKind::ConstBytes(octets) => {
                let (value, next) = self.emit_const_str(cur, octets)?;
                self.define(inst, value)?;
                return Ok(next);
            }
            InstKind::Param(index) => {
                let ty = inst
                    .ty
                    .ok_or_else(|| internal("a parameter read with no representation"))?;
                let offset = i32::try_from(*index)
                    .map_err(|_| internal("a parameter index past i32"))?
                    * VALUE_SIZE;
                let value = self.load_value(self.args_p, offset, ty)?;
                self.define(inst, value)?;
            }
            InstKind::BinOp { op, lhs, rhs } => {
                let (value, next) = self.emit_binop(cur, inst, *op, *lhs, *rhs)?;
                self.define(inst, value)?;
                return Ok(next);
            }
            InstKind::UnOp { op, operand } => {
                let (value, next) = self.emit_unop(cur, inst, *op, *operand)?;
                self.define(inst, value)?;
                return Ok(next);
            }
            InstKind::HelperCall { helper, args } => {
                if let Some(next) = self.emit_inline_helper(inst, *helper, args)? {
                    return Ok(next);
                }
                let symbol = helper_symbol(*helper)?;
                // Two rows of the table are variadic — the callable call and
                // the proven one beside it, whose arity is the call site's and
                // not the helper's — so they are the ones that pass a count.
                // See `nvs_ir::Helper::CallCallable`.
                let sig = match helper {
                    Helper::CallCallable | Helper::CallCallableProven => RuntimeSig::HelperVariadic,
                    _ => RuntimeSig::Helper,
                };
                return self.emit_helper(cur, inst, symbol, args, sig, None, 0);
            }
            // A `Core` member is native Rust behind the same `rule:errors/propagation` helper
            // entry point every runtime helper uses, so it needs no path of
            // its own here beyond naming a symbol `nvs-stdlib` registered
            // instead of one this crate's own `Helper` table does. See
            // `nvs_ir::ir::InstKind::CoreCall`. It is a call site, so it has
            // `rule:testing/debug-probes`'s probe pair, labelled with the
            // member's written name; a symbol no member row names is a helper
            // the compiler called on its own, and has none.
            InstKind::CoreCall {
                symbol,
                args,
                proven,
                ..
            } => {
                let label = nvs_stdlib::registry::member_label(symbol);
                return self.emit_helper(
                    cur,
                    inst,
                    symbol,
                    args,
                    RuntimeSig::Helper,
                    label,
                    *proven,
                );
            }
            InstKind::ExtensionCall {
                class,
                method,
                args,
            } => {
                return self.emit_extension_call(inst, class, method, args);
            }
            InstKind::Call {
                target,
                receiver,
                args,
            } => {
                return self.emit_call(cur, inst, target, *receiver, args);
            }
            InstKind::New { class, ctor, args } => {
                let desc = self.class_desc_const(class)?;
                return self.emit_new(cur, inst, desc, ctor.as_deref(), false, args);
            }
            InstKind::NewDynamic { desc, ctor, args } => {
                let (desc, _) = self.value(*desc)?;
                return self.emit_new(cur, inst, desc, ctor.as_deref(), true, args);
            }
            InstKind::ClassDescConst { class } => {
                let desc = self.class_desc_const(class)?;
                self.define(inst, desc)?;
            }
            InstKind::ShapeCodecConst { shape } => {
                let codec = self.shape_codec_const(shape.as_deref())?;
                self.define(inst, codec)?;
            }
            InstKind::PreparedConst { fact } => {
                // The word itself, with nothing baked into the unit beside it:
                // what the checker prepared is a fact about the text, so it
                // fits in the slot rather than being pointed at from it. The
                // zero word for a call site that prepared nothing, which is
                // `Self::shape_codec_const`'s answer to the same question.
                let word = nvs_ir::ir::prepared_code(*fact);
                let word = self.b.ins().iconst(types::I64, word);
                self.define(inst, word)?;
            }
            InstKind::QuerySiteConst { site, plain_binds } => {
                // The id is the site's number in the program: the function's
                // query base plus the site's rank, read from the map built
                // before the body. The zero id is a call with no site, which
                // a callable reference's thunk makes. A call the checker
                // proved binds no `secret` sets one bit above the id. The
                // base is below 2^32, so the bit is in the addend and the
                // sum never carries into it.
                let plain = match plain_binds {
                    true => nvs_stdlib::registry::QUERY_SITE_PLAIN_BINDS,
                    false => 0,
                };
                let id = match site {
                    Some(_) => {
                        let rank = inst
                            .result
                            .and_then(|result| self.query_ranks.get(&result.index()).copied())
                            .ok_or_else(|| {
                                internal("a query site the function's walk did not count")
                            })?;
                        self.base_value(BaseKind::Query, rank | plain)?
                    }
                    None => self.b.ins().iconst(types::I64, plain),
                };
                self.define(inst, id)?;
            }
            InstKind::SourceConst { source, restricted } => {
                // One address and no length beside it: the blob
                // `nvs_runtime::source` lays out carries its own, so a producer
                // spends one slot of `rule:errors/propagation`'s fixed
                // signature rather than two. Baked per call site, into a
                // read-only section the unit owns for its whole life — and the
                // zero word where the call site is not known, which is
                // `Self::shape_codec_const`'s answer to the same question.
                // A reflective call site with a restricted-act list carries it
                // behind the same bytes (`nvs_runtime::source::encode_site`).
                let carrier = match (source, restricted) {
                    (Some(source), None) => self.site_carrier(source, site_bytes(source))?,
                    (None, None) => self.b.ins().iconst(types::I64, 0),
                    (Some(source), Some(acts)) => {
                        let bytes =
                            nvs_runtime::source::encode_site(Some(&source.source()), Some(acts));
                        self.site_carrier(source, bytes)?
                    }
                    (None, Some(acts)) => {
                        let bytes = nvs_runtime::source::encode_site(None, Some(acts));
                        self.emit_owned_bytes(bytes)?.0
                    }
                };
                self.define(inst, carrier)?;
            }
            InstKind::ClassDescOf { object } => {
                let (object, _) = self.value(*object)?;
                let offset = i32::try_from(nvs_runtime::OBJ_CLASS_OFFSET)
                    .map_err(|_| internal("a class-pointer offset past i32"))?;
                let desc = self.b.ins().load(types::I64, trusted(), object, offset);
                self.define(inst, desc)?;
            }
            InstKind::ClassDescIn { subject, base } => {
                let value = self.emit_class_desc_in(*subject, base)?;
                self.define(inst, value)?;
            }
            InstKind::CallVirtual {
                lsb,
                method,
                fallback,
                receiver,
                args,
            } => {
                return self.emit_call_virtual(
                    inst,
                    *lsb,
                    method,
                    fallback.as_deref(),
                    *receiver,
                    args,
                );
            }
            InstKind::FieldGet {
                object,
                class,
                field,
            } => {
                let value = self.emit_field_get(inst, *object, class, field)?;
                self.define(inst, value)?;
                // A debug build's lend check may end in a block of its own.
                return self.current_block();
            }
            InstKind::LendPoison {
                object,
                class,
                name,
                ty,
                on,
            } => {
                self.emit_lend_poison(*object, class, name, *ty, *on)?;
            }
            InstKind::ReleaseHold { on } => return self.emit_release_hold(*on),
            InstKind::LendHold => self.lend_hold = true,
            InstKind::CopyCount {
                site,
                ty,
                before,
                after,
            } => {
                self.emit_copy_count(*site, *ty, *before, *after)?;
            }
            // `rule:classes/revocable-objects`'s two intrinsics. Neither can
            // fail, so neither has a status to check.
            InstKind::Revoke { object, site } => {
                let (object, _) = self.value(*object)?;
                let (site, _) = self.value(*site)?;
                let callee = self.runtime_ref("nvs_object_revoke", RuntimeSig::Revoke)?;
                self.b.ins().call(callee, &[object, site]);
            }
            InstKind::IsRevoked { object } => {
                let (object, _) = self.value(*object)?;
                let callee = self.runtime_ref("nvs_object_is_revoked", RuntimeSig::IsRevoked)?;
                let call = self.b.ins().call(callee, &[object]);
                let answer = self.b.inst_results(call)[0];
                self.define(inst, answer)?;
            }
            InstKind::FieldTake {
                object,
                class,
                field,
            } => {
                let value = self.emit_field_take(inst, *object, class, field)?;
                self.define(inst, value)?;
                return self.current_block();
            }
            InstKind::FieldIsInit {
                object,
                class,
                field,
            } => {
                let value = self.emit_field_is_init(*object, class, field)?;
                self.define(inst, value)?;
            }
            InstKind::FieldSlot { class, field } => {
                let slot = self.classes.slot(class, field).ok_or_else(|| {
                    CodegenError::Unsupported(format!(
                        "the property `{class}::{field}`, which this unit declares no slot for"
                    ))
                })?;
                let slot = i64::try_from(slot).map_err(|_| internal("a slot index past `i64`"))?;
                let value = self.b.ins().iconst(types::I64, slot);
                self.define(inst, value)?;
            }
            InstKind::SlotGet {
                object,
                field,
                slot,
                absent,
            } => {
                return self.emit_slot_get(cur, inst, *object, field, *slot, *absent);
            }
            InstKind::SlotProbe {
                object,
                field,
                slot,
            } => {
                let answer = self.emit_slot_probe(*object, field, *slot)?;
                self.define(inst, answer)?;
            }
            InstKind::SlotSet {
                object,
                field,
                slot,
                value,
                erased,
            } => {
                return self.emit_slot_set(inst, *object, field, *slot, *value, *erased);
            }
            InstKind::KeyGet { object, key } => {
                return self.emit_key_get(inst, *object, *key);
            }
            InstKind::KeySet { object, key, value } => {
                return self.emit_key_set(inst, *object, *key, *value);
            }
            InstKind::FieldSet {
                object,
                class,
                field,
                value,
            } => {
                self.emit_field_set(*object, class, field, *value)?;
            }
            InstKind::StaticGet { class, name } => {
                let value = self.emit_static_get(inst, class, name)?;
                self.define(inst, value)?;
                return self.current_block();
            }
            InstKind::StaticSet { class, name, value } => {
                self.emit_static_set(class, name, *value)?;
            }
            InstKind::ClassTest { value, class } => {
                let result = self.emit_class_test(*value, class)?;
                self.define(inst, result)?;
                // The inline class-word test ends in a block of its own.
                return self.current_block();
            }
            InstKind::Concat { pieces } => {
                let value = self.emit_concat(pieces)?;
                self.define(inst, value)?;
            }
            InstKind::StrAppend { target, suffix } => {
                let value = self.emit_str_append(*target, suffix)?;
                self.define(inst, value)?;
            }
            InstKind::Clone { object } => {
                let (object, _) = self.value(*object)?;
                let callee = self.runtime_ref("nvs_object_clone", RuntimeSig::PtrToPtr)?;
                let call = self.b.ins().call(callee, &[object]);
                let value = self.b.inst_results(call)[0];
                self.define(inst, value)?;
            }
            // No machine instruction at all: the operand's own Cranelift value
            // is recorded a second time under this instruction's id, with the
            // new representation. See `nvs_ir::ir::InstKind::Reinterpret` for
            // why the IR spends an instruction on a relabelling.
            InstKind::Reinterpret { operand } => {
                let (value, from) = self.value(*operand)?;
                let to = inst.ty.ok_or_else(|| {
                    internal("a value-defining instruction with no representation")
                })?;
                // An internal-consistency check with no reachable target, and
                // the roster is `nvs-ir`'s producers of this instruction.
                // `rule:types/conversion`'s enum rows go in either direction, and
                // `Ty::Enum` is a zero-byte tag over the very integer it
                // relabels to; `rule:types/conversion`'s `string as bytes` relabels a
                // `bytes` that *is* the string's allocation minus the UTF-8
                // promise. Every producer therefore shares a machine type by
                // construction, so an arrival here is a `nvs-ir` site emitting
                // a relabelling between two representations that are not one —
                // a bug in that site, never a shape the language admits, which
                // is why it is an `internal` rather than an `Unsupported`. See
                // this module's docs.
                if crate::ty::clif_ty(from) != crate::ty::clif_ty(to) {
                    return Err(internal(&format!(
                        "`reinterpret` between {from:?} and {to:?}, which do not share a machine                          type — it is a relabelling, never a bit cast"
                    )));
                }
                self.define(inst, value)?;
            }
            // The tagged-value instructions. None of them calls, none
            // allocates, and only `IsNull` and `TagIs` read a tag — see
            // `nvs_ir::Ty::Tagged` for the representation they all assume.
            InstKind::Tag { operand } => {
                let (value, from) = self.value(*operand)?;
                // A `decimal` already *is* a `Value` at the tagged width, so
                // widening one into a `mixed`/`?decimal` is the identity —
                // see `nvs_ir::Ty::Decimal`.
                if from == Ty::Decimal {
                    self.define(inst, value)?;
                    return Ok(cur);
                }
                let tag_word = if from == Ty::ClassDesc {
                    self.class_tag_word(value)
                } else {
                    let tag = tag_of(from)?;
                    self.b.ins().iconst(types::I64, i64::from(tag as u8))
                };
                let bits = match from {
                    // The payload is eight bytes; a `bool` occupies one of
                    // them, so the rest are zeroed rather than left as
                    // whatever the register held — `Self::store_value`'s own
                    // rule, applied one step earlier.
                    Ty::Bool => self.b.ins().uextend(types::I64, value),
                    // A float's payload is its bit pattern, which is what the
                    // `Value` slot holds and what `Tag::Float` promises.
                    Ty::Float => self.b.ins().bitcast(types::I64, MemFlagsData::new(), value),
                    // The arms with no reachable target, for one reason each.
                    // `Lowering::coerce` is the only producer of this
                    // instruction and it answers `(a, b) if a == b` before
                    // anything else, so a `Ty::Tagged` operand is the identity
                    // there and never arrives; a `Ty::Void` one would be a
                    // `void` call's result read as a value, which every
                    // position that could widen refuses where it is written
                    // (`E0708` under `as`, `E0707` at an implicit string
                    // site). So this is an internal-consistency check on
                    // `coerce`'s own table, and its `Untag` twin below is the
                    // same check in the other direction. Both are `internal`
                    // rather than an `Unsupported` for this module's docs'
                    // reason: no program reaches either.
                    Ty::Void | Ty::Tagged => {
                        return Err(internal(&format!(
                            "widening a value of representation {from:?} into a tagged one"
                        )));
                    }
                    _ => value,
                };
                let value = self.join_tagged(tag_word, bits);
                self.define(inst, value)?;
            }
            InstKind::Untag { operand } => {
                let (value, from) = self.value(*operand)?;
                if from != Ty::Tagged {
                    return Err(internal("`untag` of a value that is not tagged"));
                }
                let to = inst.ty.ok_or_else(|| {
                    internal("a value-defining instruction with no representation")
                })?;
                // The identity rows. A `decimal` for `InstKind::Tag`'s reason
                // exactly; a still-tagged target because narrowing a union to
                // a *narrower union* is a checker fact, not a change of
                // representation — which is what `??` over a `?(float|decimal)`
                // asks for.
                if matches!(to, Ty::Decimal | Ty::Tagged) {
                    self.define(inst, value)?;
                    return Ok(cur);
                }
                let (_, bits) = self.split_tagged(value);
                let value = match to {
                    Ty::Bool => self.b.ins().ireduce(types::I8, bits),
                    Ty::Float => self.b.ins().bitcast(types::F64, MemFlagsData::new(), bits),
                    // The `Tag` arm's check, read the other way, and over a
                    // smaller set of targets: `Ty::Tagged` is a row above
                    // rather than a refusal, since narrowing a union to a
                    // narrower union is a checker fact. What is left is a
                    // `void` call's result standing in a narrowing position,
                    // which no declaration can ask for — nothing is declared
                    // `void` but a return type, and `Lowering::coerce` reaches
                    // this instruction from a declared type alone.
                    Ty::Void => {
                        return Err(internal(&format!(
                            "narrowing a tagged value to representation {to:?}"
                        )));
                    }
                    _ => bits,
                };
                self.define(inst, value)?;
            }
            InstKind::IsNull { operand } => {
                let (value, from) = self.value(*operand)?;
                // An object-typed operand is a bare pointer, and a null one
                // *is* Novis's `null` (`nvs_runtime::object`'s own decision).
                // `nvs_ir::ir::InstKind::IsNull` names its one producer.
                if from == Ty::Object {
                    let value = self.b.ins().icmp_imm_u(IntCC::Equal, value, 0);
                    self.define(inst, value)?;
                    return Ok(cur);
                }
                if from != Ty::Tagged {
                    return Err(internal(
                        "`is.null` of a value that is neither tagged nor an object",
                    ));
                }
                let (tag_word, _) = self.split_tagged(value);
                // `Tag::Null` is the only tag whose byte is zero, and every
                // producer leaves the rest of the word zero outside the bytes
                // its own representation uses (`crate::ty::clif_ty`), so this
                // is one compare against zero with nothing to mask off.
                let value = self.b.ins().icmp_imm_u(IntCC::Equal, tag_word, 0);
                self.define(inst, value)?;
            }
            InstKind::TagIs { operand, repr } => {
                let (value, from) = self.value(*operand)?;
                if from != Ty::Tagged {
                    return Err(internal(
                        "`is.tag` of a value that is not tagged — a subject with a \
                         representation of its own carries one known tag, and `nvs_ir::lower`'s \
                         type test answers it as a constant instead",
                    ));
                }
                let (tag_word, _) = self.split_tagged(value);
                // The low byte alone, which is where this parts company with
                // `IsNull` one arm above: a `decimal` spells its scale and its
                // sign in the rest of the same word (`nvs_runtime::decimal`),
                // so a compare against the whole word would answer `false` for
                // every `decimal` but a positive zero-scaled one.
                let tag = self.b.ins().band_imm_u(tag_word, 0xff);
                let want = i64::from(tag_of(*repr)? as u8);
                let value = self.b.ins().icmp_imm_u(IntCC::Equal, tag, want);
                self.define(inst, value)?;
            }
            InstKind::ArrayNew { entries } => {
                let value = self.emit_array_new(entries)?;
                self.define(inst, value)?;
            }
            InstKind::ConstArray { recipe } => {
                let value = self.emit_const_array(recipe)?;
                self.define(inst, value)?;
            }
            InstKind::ArrayGet { array, key, absent } => {
                // The key's own representation picks nothing here: both entry
                // points tell a rendered key from an `int` by its tag. What
                // `absent` picks is the answer to a missing one, and with it
                // whether `inst.on_error` is `Some` — see `nvs_ir::AbsentKey`.
                let symbol = match absent {
                    AbsentKey::Throws => "nvs_array_required_get",
                    AbsentKey::Null => "nvs_array_optional_get",
                };
                return self.emit_helper(
                    cur,
                    inst,
                    symbol,
                    &[*array, *key],
                    RuntimeSig::Helper,
                    None,
                    0,
                );
            }
            InstKind::ArrayHasKey { array, key } => {
                // Infallible, so `inst.on_error` is `None` and the status
                // check emits no branch. The key's tag picks the lookup.
                return self.emit_helper(
                    cur,
                    inst,
                    "nvs_array_has_key_at",
                    &[*array, *key],
                    RuntimeSig::Helper,
                    None,
                    0,
                );
            }
            InstKind::ArraySole { array } => {
                let (array, _) = self.value(*array)?;
                let callee = self.runtime_ref("nvs_array_sole", RuntimeSig::PtrToPtr)?;
                let call = self.b.ins().call(callee, &[array]);
                let result = self.b.inst_results(call)[0];
                self.define(inst, result)?;
            }
            InstKind::ArraySet {
                array,
                key,
                value,
                lent,
            } => {
                // A lent entry's key is never tagged: the ownership pass lends
                // only through a `string` or `int` key.
                if *lent {
                    let (symbol, sig) = match self.value(*key)?.1 {
                        Ty::Int => ("nvs_array_set_index_lent", RuntimeSig::ArraySetIndex),
                        Ty::Str => ("nvs_array_set_lent", RuntimeSig::ArraySet),
                        _ => return Err(internal("a lent array write through a tagged key")),
                    };
                    let result = self.emit_array_write(symbol, sig, *array, Some(*key), *value)?;
                    self.define(inst, result)?;
                    return self.current_block();
                }
                // A tagged key is a `uint` subscript's, and its tag picks.
                if self.value(*key)?.1 == Ty::Tagged {
                    let (result, done) = self.emit_tagged_key_array_set(*array, *key, *value)?;
                    self.define(inst, result)?;
                    return Ok(done);
                }
                // The key operand's own representation picks the primitive,
                // exactly as in `Self::emit_array_get`.
                let (symbol, sig) = if self.value(*key)?.1 == Ty::Int {
                    ("nvs_array_set_index", RuntimeSig::ArraySetIndex)
                } else {
                    ("nvs_array_set", RuntimeSig::ArraySet)
                };
                let result = self.emit_array_write(symbol, sig, *array, Some(*key), *value)?;
                self.define(inst, result)?;
            }
            InstKind::ArrayAppend { array, value } => {
                return self.emit_array_append(inst, *array, *value);
            }
            InstKind::ArraySpread {
                array,
                subject,
                owned,
            } => {
                return self.emit_array_spread(inst, *array, *subject, *owned);
            }
            InstKind::ArrayUnset { array, key } => {
                let (array, _) = self.value(*array)?;
                let (key, _) = self.value(*key)?;
                let callee = self.runtime_ref("nvs_array_unset", RuntimeSig::ArrayUnset)?;
                let call = self.b.ins().call(callee, &[array, key]);
                let result = self.b.inst_results(call)[0];
                self.define(inst, result)?;
            }
            InstKind::ArrayNextSlot { array, from } => {
                let (array, _) = self.value(*array)?;
                let (from, _) = self.value(*from)?;
                let callee = self.runtime_ref("nvs_array_next_slot", RuntimeSig::ArrayNextSlot)?;
                let call = self.b.ins().call(callee, &[array, from]);
                let result = self.b.inst_results(call)[0];
                self.define(inst, result)?;
            }
            InstKind::ArrayKeyAt { array, slot } => {
                let (array, _) = self.value(*array)?;
                let (slot, _) = self.value(*slot)?;
                let callee = self.runtime_ref("nvs_array_key_at", RuntimeSig::ArrayKeyAt)?;
                let call = self.b.ins().call(callee, &[array, slot]);
                let result = self.b.inst_results(call)[0];
                self.define(inst, result)?;
            }
            InstKind::ArrayValueAt { array, slot } => {
                let ty = inst
                    .ty
                    .ok_or_else(|| internal("a foreach value binding with no representation"))?;
                let (array, _) = self.value(*array)?;
                let (slot, _) = self.value(*slot)?;
                let out = self.value_slot();
                let callee = self.runtime_ref("nvs_array_value_at", RuntimeSig::ArrayValueAt)?;
                self.b.ins().call(callee, &[array, slot, out]);
                let value = self.load_value(out, 0, ty)?;
                self.define(inst, value)?;
            }
            // A by-reference parameter's caller-staged one-cell slot — see
            // `nvs_ir::Ty::Ref`, which owns the representation decision. Every
            // arm is pure address/load/store: the retain and release
            // that keep the slot owning exactly one reference are ordinary
            // `Retain`/`Release` instructions `nvs_ir::lower` emits around
            // them, so nothing here has an ownership rule of its own.
            InstKind::RefSlot { init } => {
                let (value, ty) = self.value(*init)?;
                let slot = self.value_slot();
                self.store_value(slot, 0, value, ty)?;
                self.define(inst, slot)?;
            }
            InstKind::RefLoad { slot } => {
                let ty = inst
                    .ty
                    .ok_or_else(|| internal("a by-reference read with no representation"))?;
                let (slot, _) = self.value(*slot)?;
                let value = self.load_value(slot, 0, ty)?;
                self.define(inst, value)?;
            }
            InstKind::RefStore { slot, value } => {
                let (slot, _) = self.value(*slot)?;
                let (value, ty) = self.value(*value)?;
                self.store_value(slot, 0, value, ty)?;
            }
            // A literal's header carries `IMMORTAL_REFCOUNT`, so its retain
            // and release would change nothing: neither is emitted.
            InstKind::Retain { operand } => {
                let (value, ty) = self.value(*operand)?;
                if !self.immortal_literals.contains(&operand.index()) {
                    self.emit_refcount(true, value, ty)?;
                    // The inline retain ends in a block of its own.
                    return self
                        .b
                        .current_block()
                        .ok_or_else(|| internal("a retain emitted outside any block"));
                }
            }
            InstKind::Release { operand } => {
                let (value, ty) = self.value(*operand)?;
                if !self.immortal_literals.contains(&operand.index()) {
                    self.emit_refcount(false, value, ty)?;
                    // The inline release ends in a block of its own.
                    return self
                        .b
                        .current_block()
                        .ok_or_else(|| internal("a release emitted outside any block"));
                }
            }
            InstKind::TakeThrown => {
                let callee = self.runtime_ref("nvs_take_thrown", RuntimeSig::PtrToPtr)?;
                let call = self.b.ins().call(callee, &[self.ctx_p]);
                let value = self.b.inst_results(call)[0];
                self.define(inst, value)?;
            }
            InstKind::SeedRaiseSite => {
                // The carrier is baked here, on the caught edge, for the same
                // reason `Self::raise_arithmetic_error` bakes its own in the
                // cold block: the path where the call succeeded never reaches
                // this block, so it spends no instruction on the site
                // (`rule:errors/throw-is-not-slower`).
                let site = match &inst.raise_site {
                    Some(source) => self.site_carrier(source, site_bytes(source))?,
                    None => self.b.ins().iconst(types::I64, 0),
                };
                let callee = self.runtime_ref("nvs_raise_site", RuntimeSig::RaiseSite)?;
                self.b.ins().call(callee, &[self.ctx_p, site]);
            }
            InstKind::Phi { .. } => return Err(internal("a phi reached the instruction walk")),
            other => {
                return Err(CodegenError::Unsupported(describe(other)));
            }
        }
        Ok(cur)
    }

    /// `rule:errors/on-limit`'s
    /// call-stack limit: one load of [`nvs_runtime::Ctx`]'s stack-limit word,
    /// one compare against this frame's stack pointer, one
    /// predicted-not-taken branch, and an out-of-line call to
    /// [`nvs_runtime::nvs_stack_check`] whose status is checked like any other.
    ///
    /// The stack grows down, so exhaustion is an *unsigned less-than*: the
    /// addresses are real ones, and a request whose bounds were armed from a
    /// low address must not have the compare wrap.
    ///
    /// Only the **soft** address is compared here. Which of
    /// `rule:errors/stack-depth`'s two tiers a crossing is gets decided in the slow path, which is what makes
    /// two tiers cost exactly what one costs at the site.
    ///
    /// A crossing's status goes through [`Self::emit_status_check`] to the
    /// entry poll's landing block, which releases the arguments the frame
    /// owns.
    fn emit_stack_check(
        &mut self,
        _cur: Block,
        on_error: Option<BlockId>,
    ) -> Result<Block, CodegenError> {
        let offset = i32::try_from(STACK_LIMIT_OFFSET)
            .map_err(|_| internal("the stack-limit word sits past a 2 GiB offset"))?;
        let limit = self
            .b
            .ins()
            .load(types::I64, ctx_word(), self.ctx_p, offset);
        let sp = self.b.ins().get_stack_pointer(types::I64);
        let past = self.b.ins().icmp(IntCC::UnsignedLessThan, sp, limit);

        let slow = self.b.create_block();
        let cont = self.b.create_block();
        self.b.ins().brif(past, slow, &[], cont, &[]);

        self.b.switch_to_block(slow);
        let callee = self.runtime_ref("nvs_stack_check", RuntimeSig::StackCheck)?;
        let call = self.b.ins().call(callee, &[self.ctx_p, sp]);
        let status = self.b.inst_results(call)[0];
        self.emit_status_check(status, on_error)?;
        self.b.ins().jump(cont, &[]);

        self.b.switch_to_block(cont);
        Ok(cont)
    }

    /// The safepoint poll: one load of the safepoint word, one
    /// predicted-not-taken branch, and an out-of-line call to
    /// [`nvs_runtime::nvs_safepoint`] whose status is checked like any other.
    /// The word is outside the context and its address is `safepoint_p`, bound
    /// once in the ABI entry block, so the pointer hop costs a back edge
    /// nothing.
    ///
    /// This is also where the call-stack check rides, at the **first**
    /// safepoint of a non-leaf function — which is the function-entry one,
    /// since `nvs_ir::lower` emits that right after the parameters and the
    /// entry block is first in [`reachable_in_reverse_postorder`]. A loop back
    /// edge's poll gets no check: going round a loop does not grow the stack.
    ///
    /// Every poll carries `on_error`, and a stop takes it, so the landing
    /// block releases what the frame holds before the frame returns. The
    /// function-entry poll follows the last parameter, so its landing block
    /// releases the arguments. The poll's status and the stack check's both
    /// go through [`Self::emit_status_check`], which does not compile a poll
    /// with no error edge.
    fn emit_safepoint(
        &mut self,
        cur: Block,
        on_error: Option<BlockId>,
    ) -> Result<Block, CodegenError> {
        if std::mem::take(&mut self.stack_check_pending) {
            self.emit_stack_check(cur, on_error)?;
        }
        let flags = self
            .b
            .ins()
            .load(types::I64, ctx_word(), self.safepoint_p, 0);

        let slow = self.b.create_block();
        let cont = self.b.create_block();
        self.b.ins().brif(flags, slow, &[], cont, &[]);

        self.b.switch_to_block(slow);
        let callee = self.runtime_ref("nvs_safepoint", RuntimeSig::Safepoint)?;
        let call = self.b.ins().call(callee, &[self.ctx_p]);
        let status = self.b.inst_results(call)[0];
        self.emit_status_check(status, on_error)?;
        self.b.ins().jump(cont, &[]);

        self.b.switch_to_block(cont);
        Ok(cont)
    }

    /// `rule:errors/a-use-of-deprecated-code-may-log-or-throw`'s check: one load
    /// of the context's deprecation word and a predicted-not-taken branch, the
    /// shape [`Self::emit_stmt_probe`] has. The message and the site are baked
    /// into the unit once per check and materialized only on the cold path,
    /// so a request under `"ignore"` pays the load and the branch and nothing
    /// else. The helper's status is checked like any call's.
    fn emit_deprecation_check(
        &mut self,
        message: &str,
        at: &str,
        on_error: Option<BlockId>,
    ) -> Result<Block, CodegenError> {
        let offset = i32::try_from(DEPRECATED_OFFSET)
            .map_err(|_| internal("the deprecation word sits past a 2 GiB offset"))?;
        let word = self
            .b
            .ins()
            .load(types::I64, ctx_word(), self.ctx_p, offset);

        let slow = self.b.create_block();
        let cont = self.b.create_block();
        self.b.ins().brif(word, slow, &[], cont, &[]);

        self.b.switch_to_block(slow);
        let (text, text_len) = self.emit_bytes(message.as_bytes())?;
        let (site, site_len) = self.emit_bytes(at.as_bytes())?;
        let callee = self.runtime_ref("nvs_deprecated_use", RuntimeSig::Deprecated)?;
        let call = self
            .b
            .ins()
            .call(callee, &[self.ctx_p, text, text_len, site, site_len]);
        let status = self.b.inst_results(call)[0];
        self.emit_status_check(status, on_error)?;
        self.b.ins().jump(cont, &[]);

        self.b.switch_to_block(cont);
        Ok(cont)
    }

    /// `rule:classes/revocable-objects`'s check before a use of an object that
    /// may be revocable (`nvs_ir::ir::InstKind::CheckRevoked`). It loads the
    /// count word, the header line the use reads anyway, and makes one signed
    /// compare: a count with the revoked flag is negative, and the immortal
    /// count, `-1`, is not revoked, so a count below `-1` is revoked. The call
    /// of `nvs_throw_revoked` is cold, and its status is checked.
    ///
    /// **What it spends:** one load and one predicted branch per checked use.
    fn emit_check_revoked(
        &mut self,
        object: ValueId,
        site: ValueId,
        on_error: Option<BlockId>,
    ) -> Result<Block, CodegenError> {
        let (object, _) = self.value(object)?;
        let (site, _) = self.value(site)?;
        let offset = i32::try_from(nvs_runtime::OBJ_REFCOUNT_OFFSET)
            .map_err(|_| internal("a reference count past a 2 GiB offset"))?;
        let count = self.b.ins().load(types::I64, trusted(), object, offset);
        let revoked = self
            .b
            .ins()
            .icmp_imm_s(IntCC::SignedLessThan, count, IMMORTAL_REFCOUNT_I64);

        let slow = self.b.create_block();
        let cont = self.b.create_block();
        self.b.set_cold_block(slow);
        self.b.ins().brif(revoked, slow, &[], cont, &[]);

        self.b.switch_to_block(slow);
        let callee = self.runtime_ref("nvs_throw_revoked", RuntimeSig::ThrowRevoked)?;
        let call = self.b.ins().call(callee, &[self.ctx_p, object, site]);
        let status = self.b.inst_results(call)[0];
        self.emit_status_check(status, on_error)?;
        self.b.ins().jump(cont, &[]);

        self.b.switch_to_block(cont);
        Ok(cont)
    }

    /// `rule:testing/debug-probes`'s statement-boundary probe: the identical load-and-branch shape as
    /// [`Self::emit_safepoint`], against the *debug-flags* word, with no status
    /// to check because [`nvs_runtime::nvs_probe_stmt`] cannot fail.
    ///
    /// Emitted unconditionally, in every compiled unit, whether or not any
    /// request ever sets a bit — that is the entire mechanism, and the reason
    /// coverage can be switched on for a request already running. `stmt` is the
    /// program-wide number `nvs_ir::Program::stmt_spans` indexes.
    fn emit_stmt_probe(&mut self, _cur: Block, stmt: u32) -> Result<Block, CodegenError> {
        let (slow, cont) = self.emit_probe_branch()?;
        self.b.switch_to_block(slow);
        let callee = self.runtime_ref("nvs_probe_stmt", RuntimeSig::Probe)?;
        let id = self.base_value(BaseKind::Stmt, i64::from(stmt))?;
        let id = self.b.ins().ireduce(types::I32, id);
        self.b.ins().call(callee, &[self.ctx_p, id]);
        self.b.ins().jump(cont, &[]);

        self.b.switch_to_block(cont);
        Ok(cont)
    }

    /// One kept copy's count (`nvs_ir::ir::InstKind::CopyCount`): a call of
    /// `nvs_runtime::nvs_copy_count` with the site, the kind (0 for an array,
    /// 1 for a string, 2 for `bytes`) and both values' pointers. The runtime
    /// counts nothing unless the request counts copies, and nothing when the
    /// two pointers are equal. There is no status to check, because the call
    /// cannot fail. The site's id is the function's [`BaseKind::Copy`] base
    /// plus its rank ([`copy_ranks`]), a relocation the linker writes, so the
    /// bytes do not change when an earlier function's copies do.
    ///
    /// **What it spends:** one call per counted site that runs, in every
    /// build. With counting off the callee tests one context field and
    /// returns.
    fn emit_copy_count(
        &mut self,
        site: u32,
        ty: Ty,
        before: ValueId,
        after: ValueId,
    ) -> Result<(), CodegenError> {
        let kind: i64 = match ty {
            Ty::Array => 0,
            Ty::Str => 1,
            Ty::Bytes => 2,
            _ => return Err(internal("a copy count of a value that is never copied")),
        };
        let (before, _) = self.value(before)?;
        let (after, _) = self.value(after)?;
        let callee = self.runtime_ref("nvs_copy_count", RuntimeSig::CopyCount)?;
        let rank = self
            .copy_ranks
            .get(&site)
            .copied()
            .ok_or_else(|| internal("a copy site the function's walk did not count"))?;
        let site = self.base_value(BaseKind::Copy, rank)?;
        let site = self.b.ins().ireduce(types::I32, site);
        let kind = self.b.ins().iconst(types::I32, kind);
        self.b
            .ins()
            .call(callee, &[self.ctx_p, site, kind, before, after]);
        Ok(())
    }

    /// The debug switch's store of every variable at a statement
    /// (`rule:testing/a-debugged-program-is-compiled-with-a-debug-switch`).
    ///
    /// Writes every slot of the function's table: a listed variable's value as
    /// a whole `Value`, and every other slot as never assigned. So a slot read
    /// at this statement never shows a value that left scope earlier. The
    /// store takes no reference; the variable keeps its own, and
    /// [`Self::emit_debug_unset`] ends the slot before that reference goes.
    ///
    /// Then the statement's stop site, [`Self::emit_stop_site`].
    fn emit_debug_locals(
        &mut self,
        stores: &[(u32, ValueId)],
        on_error: Option<BlockId>,
    ) -> Result<Block, CodegenError> {
        let count = self.f.debug_slots.as_ref().map_or(0, Vec::len);
        if let Some(area) = self.debug_area {
            self.emit_debug_stores(area, count, stores)?;
        } else if !stores.is_empty() {
            return Err(internal("a debug store in a function with no slot table"));
        }
        self.emit_stop_site(on_error)
    }

    /// [`Self::emit_debug_locals`]'s stores into the slot area `area` of
    /// `count` slots.
    fn emit_debug_stores(
        &mut self,
        area: codegen::ir::StackSlot,
        count: usize,
        stores: &[(u32, ValueId)],
    ) -> Result<(), CodegenError> {
        let base = self.b.ins().stack_addr(types::I64, area, 0);
        let mut listed = stores.iter().peekable();
        for slot in 0..count {
            let offset = i32::try_from(slot)
                .ok()
                .and_then(|slot| slot.checked_mul(VALUE_SIZE))
                .ok_or_else(|| internal("a debug slot past i32"))?;
            match listed.next_if(|(index, _)| *index as usize == slot) {
                Some((_, id)) => {
                    let (value, ty) = self.value(*id)?;
                    self.store_value(base, offset, value, ty)?;
                }
                None => self.store_tag_and_bits(base, offset, Tag::Unset, None)?,
            }
        }
        if listed.next().is_some() {
            return Err(internal("a debug store past its function's slot table"));
        }
        Ok(())
    }

    /// Writes each of `slots` as never assigned
    /// ([`InstKind::DebugUnset`]).
    fn emit_debug_unset(&mut self, slots: &[u32]) -> Result<(), CodegenError> {
        let area = self
            .debug_area
            .ok_or_else(|| internal("a debug slot ended in a function with no slot table"))?;
        let base = self.b.ins().stack_addr(types::I64, area, 0);
        for &slot in slots {
            let offset = i32::try_from(slot)
                .ok()
                .and_then(|slot| slot.checked_mul(VALUE_SIZE))
                .ok_or_else(|| internal("a debug slot past i32"))?;
            self.store_tag_and_bits(base, offset, Tag::Unset, None)?;
        }
        Ok(())
    }

    /// A statement's stop site under the debug switch
    /// (`rule:testing/a-debugged-program-is-compiled-with-a-debug-switch`).
    ///
    /// Writes the site's number into the frame record, then tests the site's
    /// armed byte and the context's step byte with two loads and one branch to
    /// [`nvs_runtime::nvs_debug_site`], then the safepoint word with one load
    /// and one branch to
    /// [`nvs_runtime::nvs_safepoint`], so a pending pause stops here too. Both
    /// calls' statuses go to `on_error`, which releases the statement's
    /// variables.
    fn emit_stop_site(&mut self, on_error: Option<BlockId>) -> Result<Block, CodegenError> {
        let (record, sites_p, site_offset) = match &self.debug_frame {
            Some(frame) => (frame.record, frame.sites_p, frame.site),
            None => return Err(internal("a stop site in a function with no frame record")),
        };
        let site = self.debug_site;
        let record_p = self.b.ins().stack_addr(types::I64, record, 0);
        let number = self.base_value(BaseKind::Stmt, i64::from(site))?;
        self.b
            .ins()
            .istore32(ctx_word(), number, record_p, site_offset);

        let byte = i32::try_from(site).map_err(|_| internal("a stop site past 2 GiB"))?;
        let armed = self.b.ins().uload8(types::I32, ctx_word(), sites_p, byte);
        let step_offset = offset_i32(DEBUG_STEP_OFFSET)?;
        let stepping = self
            .b
            .ins()
            .uload8(types::I32, ctx_word(), self.ctx_p, step_offset);
        let armed = self.b.ins().bor(armed, stepping);
        let stop = self.b.create_block();
        let poll = self.b.create_block();
        self.b.ins().brif(armed, stop, &[], poll, &[]);

        self.b.switch_to_block(stop);
        let callee = self.runtime_ref("nvs_debug_site", RuntimeSig::DebugSite)?;
        let call = self.b.ins().call(callee, &[self.ctx_p]);
        let status = self.b.inst_results(call)[0];
        self.emit_status_check(status, on_error)?;
        self.b.ins().jump(poll, &[]);

        self.b.switch_to_block(poll);
        let flags = self
            .b
            .ins()
            .load(types::I64, ctx_word(), self.safepoint_p, 0);
        let slow = self.b.create_block();
        let cont = self.b.create_block();
        self.b.ins().brif(flags, slow, &[], cont, &[]);

        self.b.switch_to_block(slow);
        let callee = self.runtime_ref("nvs_safepoint", RuntimeSig::Safepoint)?;
        let call = self.b.ins().call(callee, &[self.ctx_p]);
        let status = self.b.inst_results(call)[0];
        self.emit_status_check(status, on_error)?;
        self.b.ins().jump(cont, &[]);

        self.b.switch_to_block(cont);
        Ok(cont)
    }

    /// A value's return under the debug switch, once the value is in the
    /// out-slot: tests the context's step byte with one load and one branch,
    /// and while it is set calls [`nvs_runtime::nvs_debug_return`], which
    /// keeps the value when the frame a step started in returns. It returns
    /// no status, so nothing is checked after it. Emits nothing without the
    /// switch.
    fn emit_debug_return(&mut self) -> Result<(), CodegenError> {
        if self.debug_frame.is_none() {
            return Ok(());
        }
        let step_offset = offset_i32(DEBUG_STEP_OFFSET)?;
        let stepping = self
            .b
            .ins()
            .uload8(types::I32, ctx_word(), self.ctx_p, step_offset);
        let call_block = self.b.create_block();
        let cont = self.b.create_block();
        self.b.ins().brif(stepping, call_block, &[], cont, &[]);

        self.b.switch_to_block(call_block);
        let callee = self.runtime_ref("nvs_debug_return", RuntimeSig::DebugReturn)?;
        let secret = self
            .b
            .ins()
            .iconst(types::I32, i64::from(self.f.debug_returns_secret));
        self.b.ins().call(callee, &[self.ctx_p, self.out_p, secret]);
        self.b.ins().jump(cont, &[]);

        self.b.switch_to_block(cont);
        Ok(())
    }

    /// A landing block's first call under the debug switch, before the block
    /// releases anything: [`nvs_runtime::nvs_debug_throw`], which stops a
    /// debugger at the throw while the frame's variables are still in place.
    /// The status it returns replaces the block's. Emits nothing outside a
    /// landing block or without the switch, and costs nothing on the path
    /// where no call failed.
    fn emit_debug_throw(&mut self) -> Result<(), CodegenError> {
        let Some(status) = self.landing_status else {
            return Ok(());
        };
        if self.debug_frame.is_none() {
            return Ok(());
        }
        let callee = self.runtime_ref("nvs_debug_throw", RuntimeSig::DebugThrow)?;
        let call = self.b.ins().call(callee, &[self.ctx_p, status]);
        self.landing_status = Some(self.b.inst_results(call)[0]);
        Ok(())
    }

    /// Returns `status` from the function. Under the debug switch, first puts
    /// the context's frame head back to the caller's record, so every way out
    /// of the function unlinks its record: a value, a throw, a stop and a
    /// failed stack check.
    fn emit_return(&mut self, status: Value) {
        if let Some(frame) = &self.debug_frame {
            let (record, head, caller) = (frame.record, frame.head, frame.caller);
            let record_p = self.b.ins().stack_addr(types::I64, record, 0);
            let outer = self.b.ins().load(types::I64, ctx_word(), record_p, caller);
            self.b.ins().store(ctx_word(), outer, self.ctx_p, head);
        }
        self.b.ins().return_(&[status]);
    }

    /// `rule:testing/debug-probes`'s conditional-edge check, emitted before a
    /// two-way branch: one load of the debug-flags word and one
    /// predicted-not-taken branch, as [`Self::emit_stmt_probe`] does.
    ///
    /// Leaves the builder in the block the plain branch belongs in, and
    /// returns the block reached when any bit is set, where the caller emits
    /// the same branch again with [`Self::emit_edge_probe`] on each edge. The
    /// flags are loaded once per branch, not once per edge, and the path with
    /// every bit off gains no jump.
    fn emit_edge_probe_check(&mut self) -> Result<Block, CodegenError> {
        let (probed, plain) = self.emit_probe_branch()?;
        self.b.switch_to_block(plain);
        Ok(probed)
    }

    /// One load of the debug-flags word and a branch on it: to the first block
    /// returned when any bit is set, and to the second when none is. Every
    /// probe starts with this, and the builder stays in the current block.
    fn emit_probe_branch(&mut self) -> Result<(Block, Block), CodegenError> {
        let offset = i32::try_from(DEBUG_FLAGS_OFFSET)
            .map_err(|_| internal("the debug-flags word sits past a 2 GiB offset"))?;
        let flags = self
            .b
            .ins()
            .load(types::I64, ctx_word(), self.ctx_p, offset);
        let probed = self.b.create_block();
        let plain = self.b.create_block();
        self.b.ins().brif(flags, probed, &[], plain, &[]);
        Ok((probed, plain))
    }

    /// Calls [`nvs_runtime::nvs_probe_edge`] for `edge`, a function-local
    /// `EdgeId` the linker adds the function's base to. Like the statement
    /// probe it has no status to check.
    fn emit_edge_probe(&mut self, edge: u32) -> Result<(), CodegenError> {
        let callee = self.runtime_ref("nvs_probe_edge", RuntimeSig::Probe)?;
        let id = self.base_value(BaseKind::Edge, i64::from(edge))?;
        let id = self.b.ins().ireduce(types::I32, id);
        self.b.ins().call(callee, &[self.ctx_p, id]);
        Ok(())
    }

    /// The function's `kind` base plus `offset`, as an `i64`. The number is a
    /// relocation the linker writes, so the bytes do not carry it
    /// ([`BaseKind`]).
    fn base_value(&mut self, kind: BaseKind, offset: i64) -> Result<Value, CodegenError> {
        if self.through_table {
            let base =
                self.table_value(crate::table_slot_symbol(&base_symbol(kind, &self.f.name)))?;
            return Ok(self.b.ins().iadd_imm_s(base, offset));
        }
        let global = match self.base_globals.get(&(kind, offset)) {
            Some(global) => *global,
            None => {
                let global = base_global(self.b.func, self.module, &self.f.name, kind, offset)?;
                self.base_globals.insert((kind, offset), global);
                global
            }
        };
        Ok(self.b.ins().symbol_value(types::I64, global))
    }

    /// A string literal: **one address, no call and no allocation**, whatever
    /// it costs to reach the expression it sits in.
    ///
    /// The whole string — a `nvs_runtime::StrHeader` and then the payload —
    /// goes into the unit's data section, so `$a["beta"]` inside a loop
    /// materializes a constant pointer rather than an `nvs_str_new` per
    /// evaluation. The header's refcount is
    /// [`nvs_runtime::IMMORTAL_REFCOUNT`]. A `Retain` or `Release` whose
    /// operand is the literal itself is not emitted at all
    /// ([`nvs_ir::ir::InstKind::is_immortal_literal`]). One that reaches the
    /// literal through a block parameter is emitted, and the runtime compares
    /// the count against the sentinel and steps over it. The data object is
    /// declared **not writable**, so a lapse in that protocol faults here
    /// instead of silently corrupting a word two requests share.
    ///
    /// The layout stays `nvs-runtime`'s: this function asks
    /// [`nvs_runtime::immortal_header_bytes`] for the bytes and does not know
    /// what is in them. What it does own is the *alignment* — a data section
    /// object has no allocator to pick one, so the header's own
    /// [`nvs_runtime::HEADER_ALIGN`] is stated here.
    fn emit_const_str(&mut self, cur: Block, bytes: &[u8]) -> Result<(Value, Block), CodegenError> {
        let value = self.emit_immortal_str(bytes)?;
        Ok((value, cur))
    }

    /// Puts a whole immortal string — header and payload — in the unit's data
    /// section and materializes its address.
    ///
    /// Identical literals in one unit share one data object
    /// ([`Literals`]).
    fn emit_immortal_str(&mut self, bytes: &[u8]) -> Result<Value, CodegenError> {
        let data = self.immortal_str_data(bytes)?;
        Ok(self.literal_address(data))
    }

    /// The data object [`Self::emit_immortal_str`] materializes the address of,
    /// as the definition itself — which is what a *second* data object holding
    /// this string in one of its slots relocates against, a relocation naming a
    /// `DataId` and never a value in some function.
    ///
    /// The first call for some bytes defines the object, and every later call
    /// in the same unit returns that one.
    fn immortal_str_data(&mut self, bytes: &[u8]) -> Result<DataId, CodegenError> {
        if let Some(&data) = self.literals.strings.get(bytes) {
            return Ok(data);
        }
        let mut object =
            Vec::with_capacity(nvs_runtime::PAYLOAD_OFFSET.saturating_add(bytes.len()));
        object.extend_from_slice(&nvs_runtime::immortal_header_bytes(bytes));
        object.extend_from_slice(bytes);

        let mut desc = DataDescription::new();
        desc.define(object.into_boxed_slice());
        desc.set_align(
            u64::try_from(nvs_runtime::HEADER_ALIGN)
                .map_err(|_| internal("a string header's alignment past u64"))?,
        );
        let data = self.define_literal_data(&desc)?;
        self.literals.strings.insert(bytes.into(), data);
        Ok(data)
    }

    /// A hole-free html template: the whole `Core\Html\Markup` in the unit's
    /// data section, at the cost of the two relocations that make it one.
    ///
    /// `rule:core-classes/html-template` promises this shape allocates nothing
    /// per execution, and an instance is only as immortal as what its slots
    /// point at — so the text is [`Self::immortal_str_data`]'s own constant and
    /// the object points at that. [`nvs_runtime::immortal_object_bytes`] writes
    /// the header, the pinned refcount and the one slot's tag, and leaves both
    /// addresses zero because neither is a number this side can know: the class
    /// word is the descriptor `nvs_stdlib` leaked for the whole process,
    /// reached through the import [`crate::class_desc_symbol`] names, and the
    /// payload is the string object beside this one. Addresses written as
    /// relocations are what lets the same emission be an artifact some later
    /// process loads
    /// (`rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`).
    fn emit_const_markup(&mut self, text: &[u8]) -> Result<Value, CodegenError> {
        let text_data = self.immortal_str_data(text)?;

        let mut desc = DataDescription::new();
        desc.define(nvs_runtime::immortal_object_bytes(&[Tag::Str]).into_boxed_slice());
        desc.set_align(
            u64::try_from(nvs_runtime::OBJ_ALIGN)
                .map_err(|_| internal("an object header's alignment past u64"))?,
        );

        let class = self.class_desc_data(nvs_runtime::CARRIER_HTML_MARKUP)?;
        let class_ref = self.module.declare_data_in_data(class, &mut desc);
        desc.write_data_addr(
            u32::try_from(nvs_runtime::OBJ_CLASS_OFFSET)
                .map_err(|_| internal("an object's class word past u32"))?,
            class_ref,
            0,
        );

        let slot = nvs_runtime::field_offset(0)
            .checked_add(nvs_runtime::Value::BITS_OFFSET)
            .ok_or_else(|| internal("an object's slot payload past the address space"))?;
        let text_ref = self.module.declare_data_in_data(text_data, &mut desc);
        desc.write_data_addr(
            u32::try_from(slot).map_err(|_| internal("an object's slot payload past u32"))?,
            text_ref,
            0,
        );

        let object = self.define_literal_data(&desc)?;
        Ok(self.literal_address(object))
    }

    /// A written duration: the whole `Core\Time\Duration` in the unit's data
    /// section, [`Self::emit_const_markup`]'s shape with an `int` slot.
    ///
    /// The class word is the one relocation, against the descriptor
    /// `nvs_stdlib` leaked for the process. The slot's payload is the count
    /// itself, in host byte order for [`nvs_runtime::immortal_object_bytes`]'s
    /// reason. Every site gets its own instance, because `==` on two objects
    /// is identity and `90m == 1h30m` is `false`.
    fn emit_const_duration(&mut self, nanos: i64) -> Result<Value, CodegenError> {
        let mut bytes = nvs_runtime::immortal_object_bytes(&[Tag::Int]);
        let slot = nvs_runtime::field_offset(0)
            .checked_add(nvs_runtime::Value::BITS_OFFSET)
            .ok_or_else(|| internal("an object's slot payload past the address space"))?;
        bytes
            .get_mut(slot..slot + 8)
            .ok_or_else(|| internal("an `int` slot past the object's bytes"))?
            .copy_from_slice(&nanos.to_ne_bytes());

        let mut desc = DataDescription::new();
        desc.define(bytes.into_boxed_slice());
        desc.set_align(
            u64::try_from(nvs_runtime::OBJ_ALIGN)
                .map_err(|_| internal("an object header's alignment past u64"))?,
        );
        let class = self.class_desc_data(nvs_stdlib::time::DURATION_NAME)?;
        let class_ref = self.module.declare_data_in_data(class, &mut desc);
        desc.write_data_addr(
            u32::try_from(nvs_runtime::OBJ_CLASS_OFFSET)
                .map_err(|_| internal("an object's class word past u32"))?,
            class_ref,
            0,
        );

        let object = self.define_literal_data(&desc)?;
        Ok(self.literal_address(object))
    }

    /// A written zone: the whole `Core\Time\Zone` in the unit's data section,
    /// [`Self::emit_const_markup`]'s shape with the `Zone` class. Its one slot
    /// is the id, an immortal string, so neither relocation names anything a
    /// request owns. No `Zone` member writes the slot, which is what makes the
    /// instance safe to share across requests and cores. Every site gets its
    /// own instance, so `==` on two written zones is identity.
    fn emit_const_zone(&mut self, id: &[u8]) -> Result<Value, CodegenError> {
        let id_data = self.immortal_str_data(id)?;

        let mut desc = DataDescription::new();
        desc.define(nvs_runtime::immortal_object_bytes(&[Tag::Str]).into_boxed_slice());
        desc.set_align(
            u64::try_from(nvs_runtime::OBJ_ALIGN)
                .map_err(|_| internal("an object header's alignment past u64"))?,
        );

        let class = self.class_desc_data(nvs_stdlib::time::ZONE_NAME)?;
        let class_ref = self.module.declare_data_in_data(class, &mut desc);
        desc.write_data_addr(
            u32::try_from(nvs_runtime::OBJ_CLASS_OFFSET)
                .map_err(|_| internal("an object's class word past u32"))?,
            class_ref,
            0,
        );

        let slot = nvs_runtime::field_offset(0)
            .checked_add(nvs_runtime::Value::BITS_OFFSET)
            .ok_or_else(|| internal("an object's slot payload past the address space"))?;
        let id_ref = self.module.declare_data_in_data(id_data, &mut desc);
        desc.write_data_addr(
            u32::try_from(slot).map_err(|_| internal("an object's slot payload past u32"))?,
            id_ref,
            0,
        );

        let object = self.define_literal_data(&desc)?;
        Ok(self.literal_address(object))
    }

    /// The address of a site's blob, `bytes`, in the unit's data section. When
    /// the code reads the site's line from its loader ([`line_is_placed`]), the
    /// blob's line word is zero in the bytes and is a relocation against the
    /// function's [`crate::line_symbol`], with the site's offset as its addend.
    fn site_carrier(
        &mut self,
        site: &nvs_ir::ir::Site,
        mut bytes: Vec<u8>,
    ) -> Result<Value, CodegenError> {
        if !line_is_placed(self.through_table, self.f, site) {
            return Ok(self.emit_owned_bytes(bytes)?.0);
        }
        let addend = nvs_runtime::source::take_line(&mut bytes, site.part.first_line);
        let line = self.line_data()?;
        let mut desc = DataDescription::new();
        desc.define(bytes.into_boxed_slice());
        let line_ref = self.module.declare_data_in_data(line, &mut desc);
        desc.write_data_addr(nvs_runtime::source::LINE_AT, line_ref, addend);
        self.define_literal(&desc)
    }

    /// The line `site` is on, for code that reads it from its loader
    /// ([`line_is_placed`]): the function's base line, which the loader writes
    /// as [`crate::line_symbol`]'s value, plus the site's offset.
    fn placed_line(&mut self, site: &nvs_ir::ir::Site) -> Result<Value, CodegenError> {
        let name = crate::line_symbol(&self.f.name);
        let global = if let Some(global) = self.slot_globals.get(&name) {
            *global
        } else {
            let data = self.line_data()?;
            let global = self.module.declare_data_in_func(data, self.b.func);
            clear_colocated(self.b.func, global);
            self.slot_globals.insert(name, global);
            global
        };
        let base = self.b.ins().symbol_value(types::I64, global);
        Ok(self.b.ins().iadd_imm_s(base, i64::from(site.offset)))
    }

    /// The imported symbol whose value is this function's base line
    /// ([`crate::line_symbol`]).
    fn line_data(&mut self) -> Result<DataId, CodegenError> {
        let name = crate::line_symbol(&self.f.name);
        self.module
            .declare_data(&name, Linkage::Import, false, false)
            .map_err(|source| CodegenError::Cranelift {
                function: self.f.name.to_string(),
                source: Box::new(source),
            })
    }

    /// Puts `bytes` in the unit's data section and materializes its address
    /// and length as two values — the shape every runtime primitive taking
    /// static bytes wants (`nvs_str_new`, and `rule:testing/debug-probes`'s call-site probes).
    fn emit_bytes(&mut self, bytes: &[u8]) -> Result<(Value, Value), CodegenError> {
        self.emit_owned_bytes(bytes.to_vec())
    }

    /// [`Self::emit_bytes`] for bytes the caller built, which the data object
    /// takes with no copy when the list has exactly their room.
    fn emit_owned_bytes(&mut self, bytes: Vec<u8>) -> Result<(Value, Value), CodegenError> {
        let len = bytes.len();
        let mut desc = DataDescription::new();
        // A zero-length literal still needs a real address to hand to its
        // consumer, which ignores the pointer when the length is zero but is
        // handed one regardless; a one-byte object is the cheapest way to keep
        // the two cases identical here.
        desc.define(if bytes.is_empty() {
            Box::new([0_u8]) as Box<[u8]>
        } else {
            bytes.into_boxed_slice()
        });
        let address = self.define_literal(&desc)?;
        let len = self.b.ins().iconst(
            types::I64,
            i64::try_from(len).map_err(|_| internal("a literal past i64 bytes"))?,
        );
        Ok((address, len))
    }

    /// Defines one read-only data object in the unit under a fresh name and
    /// materializes its address.
    ///
    /// Read-only because nothing this crate emits into a data section is ever
    /// written: a probe's bytes, a field name, and — since a literal became an
    /// immortal string — a `StrHeader` whose refcount is pinned exactly so it
    /// stays that way. Anything that did write one would be a bug in two
    /// requests at once, so the mapping is the place to catch it.
    fn define_literal(&mut self, desc: &DataDescription) -> Result<Value, CodegenError> {
        let data = self.define_literal_data(desc)?;
        Ok(self.literal_address(data))
    }

    /// [`Self::define_literal`]'s first half: the definition alone, under the
    /// same fresh name and the same read-only linkage, for a caller that wants
    /// the `DataId` rather than an address — a data object that *contains*
    /// another one names it that way.
    fn define_literal_data(&mut self, desc: &DataDescription) -> Result<DataId, CodegenError> {
        let name = format!("{LITERAL_PREFIX}{}", self.literals.count);
        self.literals.count += 1;
        if self.literals.record.is_some() {
            let line = format!(
                "{} {}\n",
                self.literals.hashed_name(&name),
                self.literals.describe(desc, &*self.module)
            );
            if let Some(record) = self.literals.record.as_mut() {
                record.push(line);
            }
        }

        let data = self
            .module
            .declare_data(&name, Linkage::Local, false, false)
            .map_err(|source| CodegenError::Cranelift {
                function: self.f.name.to_string(),
                source: Box::new(source),
            })?;
        if self.literals.digests.is_some() {
            let digest = self.literals.digest(desc, &*self.module);
            if let Some(digests) = self.literals.digests.as_mut() {
                digests.insert(data, digest);
            }
            if self.literals.pieces.is_some() {
                let piece = crate::pieces::literal_piece(
                    digest,
                    desc,
                    &*self.module,
                    self.literals.digests.as_ref(),
                );
                if let Some(pieces) = self.literals.pieces.as_mut() {
                    pieces.push(piece);
                }
            }
        }
        self.module
            .define_data(data, desc)
            .map_err(|source| CodegenError::Cranelift {
                function: self.f.name.to_string(),
                source: Box::new(source),
            })?;
        Ok(data)
    }

    /// `rule:testing/mutation-testing`'s switch: whether mutant `k` is the
    /// schema's active one. One load of the unit's active-mutant word, at
    /// [`crate::MUTANT_SWITCH_SYMBOL`], and one compare.
    fn emit_mutant_on(&mut self, k: u32) -> Result<Value, CodegenError> {
        let data = self
            .module
            .declare_data(crate::MUTANT_SWITCH_SYMBOL, Linkage::Import, true, false)
            .map_err(|source| CodegenError::Cranelift {
                function: self.f.name.to_string(),
                source: Box::new(source),
            })?;
        let global = self.module.declare_data_in_func(data, self.b.func);
        clear_colocated(self.b.func, global);
        let word_p = self.b.ins().symbol_value(types::I64, global);
        let active = self.b.ins().load(types::I32, ctx_word(), word_p, 0);
        Ok(self.b.ins().icmp_imm_u(IntCC::Equal, active, i64::from(k)))
    }

    /// One defined data object's address, in the function being emitted.
    fn literal_address(&mut self, data: DataId) -> Value {
        let global = self.module.declare_data_in_func(data, self.b.func);
        clear_colocated(self.b.func, global);
        self.b.ins().symbol_value(types::I64, global)
    }

    /// Emits one [`InstKind::BinOp`], returning both its value and the block
    /// execution continues in — which is the *entry* block for every operator
    /// but integer `%`, whose zero-divisor guard splits the flow (see
    /// [`Self::emit_int_mod`]).
    fn emit_binop(
        &mut self,
        cur: Block,
        inst: &Inst,
        op: BinOp,
        lhs: ValueId,
        rhs: ValueId,
    ) -> Result<(Value, Block), CodegenError> {
        let (l, ty) = self.value(lhs)?;
        let (r, rty) = self.value(rhs)?;
        if ty != rty {
            return Err(internal(
                "a binary operator over mismatched representations",
            ));
        }

        // A `string` or `array` comparison is a *content* comparison in the
        // runtime, not a machine instruction: both representations are a
        // pointer, so `icmp` would compare identity, which is never what `==`
        // means for either (`rule:expressions/equality-semantics`'s string and array rows). Each takes
        // a two-pointer call rather than the tagged helper convention because
        // the row is already known here — see `nvs_runtime::nvs_array_eq`.
        if matches!(ty, Ty::Str | Ty::Bytes | Ty::Array) && matches!(op, BinOp::Eq | BinOp::NotEq) {
            let (equal, next) = if matches!(ty, Ty::Array) {
                let callee = self.runtime_ref("nvs_array_eq", RuntimeSig::PtrEq)?;
                let call = self.b.ins().call(callee, &[l, r]);
                (self.b.inst_results(call)[0], cur)
            } else {
                self.emit_str_eq(l, r)?
            };
            return Ok((
                match op {
                    BinOp::Eq => equal,
                    // `bxor 1` rather than `icmp_imm 0`: the helper returns a
                    // Rust `bool`, so the byte is already exactly 0 or 1.
                    _ => self.b.ins().bxor_imm_u(equal, 1),
                },
                next,
            ));
        }

        // `rule:expressions/equality-semantics`'s object row is *identity*, so here the pointer
        // comparison the string and array rows above refuse is exactly right —
        // and it is one instruction, which is why an object pair calls nothing
        // at all. Comparing contents is `Comparable::compareTo`, a method call
        // that never reaches this instruction (`nvs_ir`'s
        // `lower_object_comparison`).
        if matches!(ty, Ty::Object) && matches!(op, BinOp::Eq | BinOp::NotEq) {
            let cc = if matches!(op, BinOp::Eq) {
                IntCC::Equal
            } else {
                IntCC::NotEqual
            };
            return Ok((self.b.ins().icmp(cc, l, r), cur));
        }

        // `null == null`, which is the only pair that reaches here in this
        // representation: a `null` against anything else is either `rule:expressions/disjoint-comparison-refused`'s disjoint refusal (`E0466`) or a tagged operand, and `$x ==
        // null` over a `?T` is lowered as a tag test rather than as this
        // instruction. Both operands are the one value the type has, so the
        // answer is a constant and PHP's is the same one.
        if matches!(ty, Ty::Null) && matches!(op, BinOp::Eq | BinOp::NotEq) {
            let answer = i64::from(matches!(op, BinOp::Eq));
            return Ok((self.b.ins().iconst(types::I8, answer), cur));
        }

        let signed = matches!(ty, Ty::Int);
        let float = matches!(ty, Ty::Float);
        let integral = matches!(ty, Ty::Int | Ty::Uint | Ty::Bool);
        if !float && !integral {
            // An internal-consistency check with no reachable target left, and
            // the roster is the rows above plus this one. Equality is
            // answered for a `string`, a `bytes`, an `array<T>`, an object, an
            // enum case (through `Reinterpret` to its backing integer, in
            // `nvs-ir`, at every site that compares one — a written `==`,
            // `rule:types/single-value-types`'s membership chain, and a `match` or a `switch`
            // label chain) and `null`; ordering is refused where it is *written*
            // for every representation that is not a number or a `bool`
            // (`E0715`, and `E0411` for the object family), and `decimal`'s own
            // rows never arrive here at all — `lower_decimal_binary`
            // rewrites each into a helper call.
            // `Ty::Tagged` never arrives either: its equality is
            // `Helper::Identical`, its ordering the `Helper::ValueLt` family
            // and its arithmetic and bitwise rows the `Helper::ValueAdd` one,
            // each chosen from the operands' runtime tags in `nvs-ir` rather
            // than from a representation neither side has. What is left is the
            // representations no source expression has at all (`ClassDesc`,
            // `Ref`) and one it *can* produce and never hands to an operator:
            // a `void` call is refused wherever it is written, as an operand
            // of every binary and unary spelling (`E0718`), as the value a
            // condition tests (`E0719`) and as an operand of `.` (`E0707`), so
            // `Ty::Void` reaches no instruction rather than being absent from
            // the language. The `float` rows do not reach here at all — they
            // are `integral`'s sibling below — and arithmetic over an operand
            // `rule:types/arithmetic` tabulates no row for is `E0716` where it
            // is written.
            // An empty roster is what makes this an `internal` rather than an
            // `Unsupported`: see this module's docs.
            return Err(internal(&format!("a `{op:?}` over representation {ty:?}")));
        }

        // The one operator whose flow is not straight-line — it owns its own
        // continuation block, so it returns rather than falling through to the
        // single-value tail below.
        if matches!(op, BinOp::Mod) && matches!(ty, Ty::Int | Ty::Uint) {
            return self.emit_int_mod(inst, l, r, signed);
        }
        // The other one, and for a second reason on top of the trap it also
        // guards: `rule:types/arithmetic` types integer `/` as a union, so its result is
        // a *tagged* value rather than this function's one representation and
        // it could not join the table below either. See `Self::emit_int_div`.
        if matches!(op, BinOp::Div) && matches!(ty, Ty::Int | Ty::Uint) {
            return self.emit_int_div(inst, l, r, signed);
        }
        // `Core\Math::quotient`, inline. See `Self::emit_truncating_int_div`.
        if matches!(op, BinOp::IntDiv) && matches!(ty, Ty::Int) {
            return self.emit_truncating_int_div(inst, l, r);
        }
        // The remaining integer rows, which own a continuation block for
        // the same reason: `rule:types/arithmetic` makes `+`, `-` and `*` throw on
        // overflow rather than wrap. See `Self::emit_checked_int_arith`.
        if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) && matches!(ty, Ty::Int | Ty::Uint) {
            return self.emit_checked_int_arith(inst, op, l, r, signed);
        }
        // And the shifts, whose count is a value PHP judges rather than a
        // field the machine masks. See `Self::emit_shift`.
        if matches!(op, BinOp::Shl | BinOp::Shr) && matches!(ty, Ty::Int | Ty::Uint) {
            return self.emit_shift(cur, inst, op, l, r, signed);
        }
        // And `**`, the one row in this table that is not a bounded run of
        // instructions at all. See `Self::emit_int_pow`.
        if matches!(op, BinOp::Pow) && matches!(ty, Ty::Int | Ty::Uint) {
            return self.emit_int_pow(inst, l, r, signed);
        }
        // And the float `/`, the last row that owns a continuation block.
        // `rule:types/arithmetic` refuses the zero divisor *before* the operand types are
        // consulted, so there is one rule and not two: `1.0 / 0` throws
        // exactly where `1 / 0` does rather than handing back IEEE's infinity,
        // and `Core\Math::divide` is the spelling for the IEEE answer.
        //
        // The guard is `Div` alone, and neither sibling it could cover has a
        // row to guard. A `float` operand of `%` never reaches this function —
        // it is `E0717` where it is written, that section making `%` the
        // integer operator — and `**` has no divisor at all, so `0.0 ** -1`
        // stays IEEE's infinity, the row naming `/ 0` and nothing else.
        if matches!(op, BinOp::Div) && float {
            // `fcmp Equal` rather than a bit test: `-0.0 == 0.0`, so
            // `1.0 / -0.0` throws too instead of answering `-INF`. A `NaN`
            // divisor compares unequal and divides, which is the `NAN` it
            // would have been either way.
            let zero = self.b.ins().f64const(0.0);
            let by_zero = self.b.ins().fcmp(FloatCC::Equal, r, zero);
            let raise = self.b.create_block();
            let cont = self.b.create_block();
            self.b.ins().brif(by_zero, raise, &[], cont, &[]);

            self.b.switch_to_block(raise);
            self.raise_arithmetic_error(inst, b"Division by zero")?;

            self.b.switch_to_block(cont);
            return Ok((self.b.ins().fdiv(l, r), cont));
        }

        let value = match op {
            BinOp::Add if float => self.b.ins().fadd(l, r),
            BinOp::Sub if float => self.b.ins().fsub(l, r),
            BinOp::Mul if float => self.b.ins().fmul(l, r),
            // The one arm here that is a *call*: there is no `fpow`
            // instruction on any target Cranelift supports and no
            // `LibCall::Pow` to defer to, so `rule:types/arithmetic`'s float `**` row has
            // to leave the compiled function. It goes direct rather than
            // through `rule:errors/propagation`'s helper convention for the reason this
            // module's docs give — the row's representation is already known
            // here and `f64::powf` raises nothing — which is the same trade
            // the `nvs_str_eq` arm above makes.
            BinOp::Pow if float => {
                let callee = self.runtime_ref("nvs_float_pow", RuntimeSig::FloatPow)?;
                let call = self.b.ins().call(callee, &[l, r]);
                self.b.inst_results(call)[0]
            }
            // Reached only by `Ty::Bool`, the non-numeric member of `integral`
            // above: every `Ty::Int`/`Ty::Uint` pair has already gone to
            // `Self::emit_checked_int_arith`, which is where `rule:types/arithmetic`'s
            // overflow throw lives. No `bool` arithmetic exists in the
            // language, so in practice these arms are the table's
            // exhaustiveness and nothing else.
            BinOp::Add => self.b.ins().iadd(l, r),
            BinOp::Sub => self.b.ins().isub(l, r),
            BinOp::Mul => self.b.ins().imul(l, r),
            // `rule:types/arithmetic` preserves the operand type across these rows and
            // they cannot fail, so unlike the shifts they are one instruction
            // in the straight-line table. `Ty::Bool` reaches them too and is
            // exactly right there: a `bool` is one byte holding 0 or 1.
            BinOp::BitAnd => self.b.ins().band(l, r),
            BinOp::BitOr => self.b.ins().bor(l, r),
            BinOp::BitXor => self.b.ins().bxor(l, r),
            BinOp::Eq | BinOp::NotEq | BinOp::Lt | BinOp::LtEq | BinOp::Gt | BinOp::GtEq => {
                if float {
                    let cc = match op {
                        BinOp::Eq => FloatCC::Equal,
                        BinOp::NotEq => FloatCC::NotEqual,
                        BinOp::Lt => FloatCC::LessThan,
                        BinOp::LtEq => FloatCC::LessThanOrEqual,
                        BinOp::Gt => FloatCC::GreaterThan,
                        _ => FloatCC::GreaterThanOrEqual,
                    };
                    self.b.ins().fcmp(cc, l, r)
                } else {
                    let cc = match (op, signed) {
                        (BinOp::Eq, _) => IntCC::Equal,
                        (BinOp::NotEq, _) => IntCC::NotEqual,
                        (BinOp::Lt, true) => IntCC::SignedLessThan,
                        (BinOp::Lt, false) => IntCC::UnsignedLessThan,
                        (BinOp::LtEq, true) => IntCC::SignedLessThanOrEqual,
                        (BinOp::LtEq, false) => IntCC::UnsignedLessThanOrEqual,
                        (BinOp::Gt, true) => IntCC::SignedGreaterThan,
                        (BinOp::Gt, false) => IntCC::UnsignedGreaterThan,
                        (_, true) => IntCC::SignedGreaterThanOrEqual,
                        (_, false) => IntCC::UnsignedGreaterThanOrEqual,
                    };
                    self.b.ins().icmp(cc, l, r)
                }
            }
            // `<=>`, spelled "less, else equal, else 1" rather than as the
            // tidier `(a > b) - (a < b)`. The two agree everywhere except on a
            // `NaN` operand, where every float comparison is false: the second
            // formula would answer `0` — "equal" — for a pair that is not, and
            // PHP answers `1`. Two `select`s and no branch, which is why the
            // spelling that is correct is also the one that is cheap.
            BinOp::Cmp => {
                let (less, equal) = if float {
                    (
                        self.b.ins().fcmp(FloatCC::LessThan, l, r),
                        self.b.ins().fcmp(FloatCC::Equal, l, r),
                    )
                } else {
                    let cc = if signed {
                        IntCC::SignedLessThan
                    } else {
                        IntCC::UnsignedLessThan
                    };
                    (
                        self.b.ins().icmp(cc, l, r),
                        self.b.ins().icmp(IntCC::Equal, l, r),
                    )
                };
                let below = self.b.ins().iconst(types::I64, -1);
                let same = self.b.ins().iconst(types::I64, 0);
                let above = self.b.ins().iconst(types::I64, 1);
                let not_below = self.b.ins().select(equal, same, above);
                self.b.ins().select(less, below, not_below)
            }
            // An internal-consistency check with no reachable target left, and
            // it is the *operator* half of the representation one above rather
            // than a second copy of it. Everything arriving here shares one
            // representation and it is `float` or `bool`, the ones `integral`
            // and `float` admit that the early returns above do not handle —
            // so every pair left over is refused where it is written.
            // `Shl`/`Shr` over either is `E0706`, `rule:types/arithmetic`'s `& | ^ ~ << >>` row being `int` and `uint` alone.
            // `Div`/`Mod`/`Pow` over a `bool` is `E0716`: that section's
            // arithmetic rows are the numeric types, and a `bool` is PHP's
            // "convert to an `int` first" and nothing else. `Mod` over a
            // `float` is `E0717`, the one refusal both operands are numbers
            // for — the `Core\Math::remainder` registry row makes `%` the integer
            // operator, so the floating-point remainder is that member.
            // `Ty::Decimal` and `Ty::Tagged` never arrive: `nvs-ir` rewrites
            // the first into the `Helper::Decimal*` family and the second into
            // the `Helper::ValueAdd` one, both chosen a crate up from a
            // representation this function would have to guess.
            other => {
                return Err(internal(&format!("the binary operator {other:?}")));
            }
        };
        Ok((value, cur))
    }

    /// Integer `%`, with the two divisors that would otherwise **trap the
    /// whole process** dealt with before the machine instruction runs.
    ///
    /// A trap is a request-isolation failure, not a wrong answer, so neither case may reach `srem`/`urem`:
    ///
    /// * **A zero divisor** throws `ArithmeticError`, carrying
    ///   PHP's own `Modulo by zero` message. That is the branch: compare,
    ///   branch to a block that raises and takes this instruction's error edge
    ///   ([`nvs_ir::ir::Inst::on_error`]), carry on in a fresh one. The
    ///   not-taken side costs a compare and a predicted branch, which is the
    ///   same shape and the same cost as `rule:errors/propagation`'s status check.
    /// * **`i64::MIN % -1`** does not throw, because it is not an overflow:
    ///   `x % -1` is exactly `0` for every `x`, which is representable, so the
    ///   result is `0`. The divisor is rewritten to `1` when it is `-1` — a compare and a
    ///   `select`, no branch, and `x % 1` is `0` by the same identity.
    ///
    /// The unsigned case needs only the zero guard: `urem` has no second
    /// trapping input.
    ///
    /// The exception is built by [`nvs_runtime::nvs_raise_new`] from a
    /// descriptor address relocated in — see [`crate::Classes`] —
    /// rather than by a helper's `Fault`, which could only ever name
    /// `RuntimeError`.
    fn emit_int_mod(
        &mut self,
        inst: &Inst,
        lhs: Value,
        rhs: Value,
        signed: bool,
    ) -> Result<(Value, Block), CodegenError> {
        let by_zero = self.b.ins().icmp_imm_s(IntCC::Equal, rhs, 0);
        let raise = self.b.create_block();
        let cont = self.b.create_block();
        self.b.ins().brif(by_zero, raise, &[], cont, &[]);

        self.b.switch_to_block(raise);
        self.raise_arithmetic_error(inst, b"Modulo by zero")?;

        self.b.switch_to_block(cont);
        let value = if signed {
            let minus_one = self.b.ins().icmp_imm_s(IntCC::Equal, rhs, -1);
            let one = self.b.ins().iconst(types::I64, 1);
            let divisor = self.b.ins().select(minus_one, one, rhs);
            self.b.ins().srem(lhs, divisor)
        } else {
            self.b.ins().urem(lhs, rhs)
        };
        Ok((value, cont))
    }

    /// Integer `/`, whose result is `rule:types/arithmetic`'s `int|float` union — "PHP-
    /// exact, so `6/3` is an integer and `7/2` is a float" — and therefore the
    /// one arithmetic operator that produces a [`Ty::Tagged`] value rather
    /// than a machine one.
    ///
    /// Which of the two it produces is a **runtime** question, so it is a
    /// branch and not a type: the quotient is an integer exactly where the
    /// remainder is zero. Guards stand in front of it, and each is a
    /// trap — a request-isolation failure — rather than a wrong answer, so none may reach `sdiv`/`udiv`:
    ///
    /// * **A zero divisor** throws `ArithmeticError` carrying
    ///   PHP's own `Division by zero` message, exactly as
    ///   [`Self::emit_int_mod`] does and by the same route: the exception is
    ///   built by [`nvs_runtime::nvs_raise_new`] from a baked-in descriptor
    ///   address, since a helper's `Fault` could only ever name `RuntimeError`.
    /// * **`i64::MIN / -1`** is the signed overflow, and it is not an integer
    ///   at all: PHP answers the `float` `9.2233720368548E+18`, which is
    ///   exactly what the inexact arm here computes. So it joins "the
    ///   remainder is not zero" in choosing that arm rather than becoming a
    ///   second throw — no `sdiv` runs on it.
    /// * **`i64::MIN % -1`** would trap the *remainder* the same way, so the
    ///   divisor feeding `srem` is rewritten to `1` when it is `-1`, which
    ///   `emit_int_mod` explains: `x % -1` and `x % 1` are both `0` for every
    ///   `x`. The `sdiv` on the exact arm keeps the real divisor, being
    ///   reachable only where neither overflow guard fired.
    fn emit_int_div(
        &mut self,
        inst: &Inst,
        lhs: Value,
        rhs: Value,
        signed: bool,
    ) -> Result<(Value, Block), CodegenError> {
        let by_zero = self.b.ins().icmp_imm_s(IntCC::Equal, rhs, 0);
        let raise = self.b.create_block();
        let cont = self.b.create_block();
        self.b.ins().brif(by_zero, raise, &[], cont, &[]);

        self.b.switch_to_block(raise);
        self.raise_arithmetic_error(inst, b"Division by zero")?;

        self.b.switch_to_block(cont);
        let exact = if signed {
            let minus_one = self.b.ins().icmp_imm_s(IntCC::Equal, rhs, -1);
            let one = self.b.ins().iconst(types::I64, 1);
            let divisor = self.b.ins().select(minus_one, one, rhs);
            let remainder = self.b.ins().srem(lhs, divisor);
            let divides = self.b.ins().icmp_imm_s(IntCC::Equal, remainder, 0);
            let min = self.b.ins().iconst(types::I64, i64::MIN);
            let is_min = self.b.ins().icmp(IntCC::Equal, lhs, min);
            let overflows = self.b.ins().band(is_min, minus_one);
            let in_range = self.b.ins().bxor_imm_u(overflows, 1);
            self.b.ins().band(divides, in_range)
        } else {
            let remainder = self.b.ins().urem(lhs, rhs);
            self.b.ins().icmp_imm_s(IntCC::Equal, remainder, 0)
        };

        let integral = self.b.create_block();
        let fractional = self.b.create_block();
        let merge = self.b.create_block();
        self.b.append_block_param(merge, types::I128);
        self.b.ins().brif(exact, integral, &[], fractional, &[]);

        self.b.switch_to_block(integral);
        let quotient = if signed {
            self.b.ins().sdiv(lhs, rhs)
        } else {
            self.b.ins().udiv(lhs, rhs)
        };
        let tag = tag_of(if signed { Ty::Int } else { Ty::Uint })?;
        let tag_word = self.b.ins().iconst(types::I64, i64::from(tag as u8));
        let tagged = self.join_tagged(tag_word, quotient);
        self.b
            .ins()
            .jump(merge, &[codegen::ir::BlockArg::Value(tagged)]);

        self.b.switch_to_block(fractional);
        let (left, right) = if signed {
            (
                self.b.ins().fcvt_from_sint(types::F64, lhs),
                self.b.ins().fcvt_from_sint(types::F64, rhs),
            )
        } else {
            (
                self.b.ins().fcvt_from_uint(types::F64, lhs),
                self.b.ins().fcvt_from_uint(types::F64, rhs),
            )
        };
        let quotient = self.b.ins().fdiv(left, right);
        let bits = self
            .b
            .ins()
            .bitcast(types::I64, MemFlagsData::new(), quotient);
        let tag = tag_of(Ty::Float)?;
        let tag_word = self.b.ins().iconst(types::I64, i64::from(tag as u8));
        let tagged = self.join_tagged(tag_word, bits);
        self.b
            .ins()
            .jump(merge, &[codegen::ir::BlockArg::Value(tagged)]);

        self.b.switch_to_block(merge);
        let value = self.b.block_params(merge)[0];
        Ok((value, merge))
    }

    /// `Core\Math::quotient` over two `int`s ([`BinOp::IntDiv`]): the quotient
    /// truncated toward zero, as an `int`, with no call.
    ///
    /// The two inputs that would trap `sdiv` throw `ArithmeticError` first,
    /// each with the message the member's helper throws, so the inline form
    /// and a callable value made from the member fail the same way:
    ///
    /// * **A zero divisor** throws [`nvs_stdlib::math::INT_DIV_BY_ZERO`].
    /// * **`i64::MIN / -1`** throws [`nvs_stdlib::math::INT_DIV_OVERFLOW`]:
    ///   its exact answer is one past `int`'s largest value.
    ///
    /// Each guard is a compare and a branch to a cold block, the same shape as
    /// [`Self::emit_int_mod`]'s zero guard.
    fn emit_truncating_int_div(
        &mut self,
        inst: &Inst,
        lhs: Value,
        rhs: Value,
    ) -> Result<(Value, Block), CodegenError> {
        let by_zero = self.b.ins().icmp_imm_s(IntCC::Equal, rhs, 0);
        let zero_raise = self.b.create_block();
        let nonzero = self.b.create_block();
        self.b.ins().brif(by_zero, zero_raise, &[], nonzero, &[]);

        self.b.switch_to_block(zero_raise);
        self.raise_arithmetic_error(inst, nvs_stdlib::math::INT_DIV_BY_ZERO.as_bytes())?;

        self.b.switch_to_block(nonzero);
        let minus_one = self.b.ins().icmp_imm_s(IntCC::Equal, rhs, -1);
        let min = self.b.ins().iconst(types::I64, i64::MIN);
        let is_min = self.b.ins().icmp(IntCC::Equal, lhs, min);
        let overflows = self.b.ins().band(is_min, minus_one);
        let overflow_raise = self.b.create_block();
        let cont = self.b.create_block();
        self.b.ins().brif(overflows, overflow_raise, &[], cont, &[]);

        self.b.switch_to_block(overflow_raise);
        self.raise_arithmetic_error(inst, nvs_stdlib::math::INT_DIV_OVERFLOW.as_bytes())?;

        self.b.switch_to_block(cont);
        Ok((self.b.ins().sdiv(lhs, rhs), cont))
    }

    /// Integer `+`, `-` and `*`, which `rule:types/arithmetic` makes **throw
    /// `ArithmeticError`** rather than wrap — the divergence from PHP that
    /// rule is "least willing to trade", because a silent promotion to `float`
    /// changes a binding's type behind its declaration and a silent wrap is
    /// the classic size-computation bug.
    ///
    /// The check is the machine's own: Cranelift's `sadd_overflow` family
    /// answers the flag the CPU already sets, so the not-taken side costs one
    /// predicted branch on top of the arithmetic instruction and no extra
    /// compare at all — cheaper than the zero-divisor guard next door, which
    /// has to synthesize its own condition. The overflow edge is
    /// [`nvs_ir::ir::Inst::on_error`]'s, exactly as [`Self::emit_int_mod`]'s
    /// is, so this function owns a continuation block and its caller must use
    /// the one it returns.
    ///
    /// The unsigned rows are genuinely different instructions and not the
    /// same ones read differently: `uadd_overflow` reports a carry out of bit
    /// 63 where `sadd_overflow` reports a sign flip, which is what makes
    /// `uint` arithmetic exact over `0 … 2^64−1` rather than over `int`'s
    /// range.
    fn emit_checked_int_arith(
        &mut self,
        inst: &Inst,
        op: BinOp,
        lhs: Value,
        rhs: Value,
        signed: bool,
    ) -> Result<(Value, Block), CodegenError> {
        let (value, overflowed) = match (op, signed) {
            (BinOp::Add, true) => self.b.ins().sadd_overflow(lhs, rhs),
            (BinOp::Add, false) => self.b.ins().uadd_overflow(lhs, rhs),
            (BinOp::Sub, true) => self.b.ins().ssub_overflow(lhs, rhs),
            (BinOp::Sub, false) => self.b.ins().usub_overflow(lhs, rhs),
            (BinOp::Mul, true) => self.b.ins().smul_overflow(lhs, rhs),
            (BinOp::Mul, false) => self.b.ins().umul_overflow(lhs, rhs),
            (other, _) => {
                return Err(internal(&format!(
                    "a checked integer arithmetic guard over {other:?}"
                )));
            }
        };
        let message: &[u8] = match op {
            BinOp::Add => b"Integer addition overflowed",
            BinOp::Sub => b"Integer subtraction overflowed",
            _ => b"Integer multiplication overflowed",
        };
        self.emit_overflow_guard(inst, value, overflowed, message)
    }

    /// `<<` and `>>`, whose count PHP *judges* where the machine merely masks
    /// it — rules none of which x86 or aarch64 gives for free:
    ///
    /// * **A negative count throws** `ArithmeticError`, carrying PHP's own
    ///   `Bit shift by negative number` message. Only the signed row can
    ///   produce one, so only it owns the guard and the continuation block —
    ///   which is why `nvs_ir::lower` marks a shift fallible on
    ///   [`nvs_ir::ty::Ty::Int`] and not on `Ty::Uint`.
    /// * **A count of 64 or more answers all-zeros, or all-sign.** `ishl`
    ///   masks the count to 6 bits, so `1 << 64` would be `1`; PHP answers
    ///   `0`. The correction is a `select` on an unsigned compare rather than
    ///   a branch, since both arms are one instruction and neither is cold.
    /// * **`>>` reads its operand's signedness**, `rule:types/arithmetic` making it
    ///   arithmetic on an `int` and logical on a `uint`. That is `sshr` versus
    ///   `ushr`, and it is also what the past-the-width arm fills with: the
    ///   sign bit for the first, zero for the second.
    fn emit_shift(
        &mut self,
        cur: Block,
        inst: &Inst,
        op: BinOp,
        lhs: Value,
        rhs: Value,
        signed: bool,
    ) -> Result<(Value, Block), CodegenError> {
        let mut cur = cur;
        if signed {
            let zero = self.b.ins().iconst(types::I64, 0);
            let negative = self.b.ins().icmp(IntCC::SignedLessThan, rhs, zero);
            let raise = self.b.create_block();
            let cont = self.b.create_block();
            self.b.ins().brif(negative, raise, &[], cont, &[]);

            self.b.switch_to_block(raise);
            self.raise_arithmetic_error(inst, b"Bit shift by negative number")?;

            self.b.switch_to_block(cont);
            cur = cont;
        }
        // Unsigned, and correct for both rows: the signed one has already
        // refused every negative count above, so what reaches here is a
        // magnitude either way.
        let width = self.b.ins().iconst(types::I64, 64);
        let past_width = self
            .b
            .ins()
            .icmp(IntCC::UnsignedGreaterThanOrEqual, rhs, width);
        let arithmetic = signed && matches!(op, BinOp::Shr);
        let shifted = match (op, arithmetic) {
            (BinOp::Shl, _) => self.b.ins().ishl(lhs, rhs),
            (_, true) => self.b.ins().sshr(lhs, rhs),
            _ => self.b.ins().ushr(lhs, rhs),
        };
        let saturated = if arithmetic {
            let top = self.b.ins().iconst(types::I64, 63);
            self.b.ins().sshr(lhs, top)
        } else {
            self.b.ins().iconst(types::I64, 0)
        };
        Ok((self.b.ins().select(past_width, saturated, shifted), cur))
    }

    /// Integer `**` — square-and-multiply, with `rule:types/arithmetic`'s overflow throw
    /// checked at **every** step rather than only on the result.
    ///
    /// This is the only operator in the table whose emission is a *loop*, and
    /// it is one because no target has an integer power instruction: the
    /// exponent's bits are walked low to high, the accumulator taking a factor
    /// on each set bit and the running square doubling its exponent on each
    /// step. At most 64 iterations, and the usual small exponent leaves long
    /// before that.
    ///
    /// These details are load-bearing:
    ///
    /// * **The square is not taken after the last set bit.** `2 ** 62` would
    ///   otherwise overflow on a `base` nothing then multiplies by, reporting
    ///   a failure for a representable answer. So the exhaustion test happens
    ///   between the multiply and the square, not at the top of the loop only.
    /// * **The product's overflow flag is masked by the bit.** The multiply is
    ///   computed unconditionally — `smul_overflow` cannot straddle two blocks,
    ///   the same constraint [`Self::emit_overflow_guard`] documents — and a
    ///   `select` keeps it or drops it, so its overflow is only a throw on the
    ///   step that actually wanted the factor.
    /// * **A negative exponent throws**, except over a base of `1` or `-1`.
    ///   `rule:types/arithmetic`'s row is "the same type … no wrap, no promotion to
    ///   `float`", so `2 ** -1` has no `int` to answer and PHP's `0.5` is
    ///   exactly the promotion that row refuses; `1 ** -1` and `(-1) ** -3` do
    ///   have one, and answering it costs nothing on the hot path because the
    ///   whole decision sits behind the sign test. A `uint` exponent cannot be
    ///   negative, so the unsigned row carries no guard at all — which is why
    ///   `nvs_ir::lower` marks `**` fallible on both, and only this function
    ///   knows the two rows raise for different reasons.
    fn emit_int_pow(
        &mut self,
        inst: &Inst,
        base: Value,
        exponent: Value,
        signed: bool,
    ) -> Result<(Value, Block), CodegenError> {
        let done = self.b.create_block();
        self.b.append_block_param(done, types::I64);
        let overflow = self.b.create_block();
        // The accumulator, the running square, and what is left of the
        // exponent — carried as block parameters because this is a loop and
        // `FunctionBuilder` has no other way to phi them.
        let header = self.b.create_block();
        for _ in 0..3 {
            self.b.append_block_param(header, types::I64);
        }
        let one = self.b.ins().iconst(types::I64, 1);

        if signed {
            let negative_exponent = self.b.create_block();
            let start = self.b.create_block();
            let negative = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, exponent, 0);
            self.b
                .ins()
                .brif(negative, negative_exponent, &[], start, &[]);

            self.b.switch_to_block(negative_exponent);
            let reciprocal = self.b.create_block();
            let raise = self.b.create_block();
            let is_one = self.b.ins().icmp_imm_s(IntCC::Equal, base, 1);
            let is_minus_one = self.b.ins().icmp_imm_s(IntCC::Equal, base, -1);
            let unit = self.b.ins().bor(is_one, is_minus_one);
            self.b.ins().brif(unit, reciprocal, &[], raise, &[]);

            self.b.switch_to_block(raise);
            self.raise_arithmetic_error(inst, b"Negative exponent has no integer result")?;

            // `base` is `1` or `-1` here, so `1/base` is `base` — and the
            // answer alternates with the exponent's parity for the second and
            // is constantly `1` for the first, which `select` gives at once.
            self.b.switch_to_block(reciprocal);
            let bit = self.b.ins().band_imm_u(exponent, 1);
            let odd = self.b.ins().icmp_imm_u(IntCC::NotEqual, bit, 0);
            let value = self.b.ins().select(odd, base, one);
            self.b
                .ins()
                .jump(done, &[codegen::ir::BlockArg::Value(value)]);

            self.b.switch_to_block(start);
        }
        self.b.ins().jump(
            header,
            &[
                codegen::ir::BlockArg::Value(one),
                codegen::ir::BlockArg::Value(base),
                codegen::ir::BlockArg::Value(exponent),
            ],
        );

        self.b.switch_to_block(header);
        let accumulator = self.b.block_params(header)[0];
        let square = self.b.block_params(header)[1];
        let remaining = self.b.block_params(header)[2];
        let body = self.b.create_block();
        let exhausted = self.b.ins().icmp_imm_u(IntCC::Equal, remaining, 0);
        self.b.ins().brif(
            exhausted,
            done,
            &[codegen::ir::BlockArg::Value(accumulator)],
            body,
            &[],
        );

        self.b.switch_to_block(body);
        let bit = self.b.ins().band_imm_u(remaining, 1);
        let odd = self.b.ins().icmp_imm_u(IntCC::NotEqual, bit, 0);
        let (product, product_overflowed) = if signed {
            self.b.ins().smul_overflow(accumulator, square)
        } else {
            self.b.ins().umul_overflow(accumulator, square)
        };
        let wanted = self.b.ins().band(odd, product_overflowed);
        let multiplied = self.b.create_block();
        self.b.ins().brif(wanted, overflow, &[], multiplied, &[]);

        self.b.switch_to_block(multiplied);
        let next_accumulator = self.b.ins().select(odd, product, accumulator);
        // Logical, on both rows: the signed one refused every negative
        // exponent above, so what is left here is a magnitude either way.
        let next_remaining = self.b.ins().ushr_imm_u(remaining, 1);
        let squaring = self.b.create_block();
        let last = self.b.ins().icmp_imm_u(IntCC::Equal, next_remaining, 0);
        self.b.ins().brif(
            last,
            done,
            &[codegen::ir::BlockArg::Value(next_accumulator)],
            squaring,
            &[],
        );

        self.b.switch_to_block(squaring);
        let (next_square, square_overflowed) = if signed {
            self.b.ins().smul_overflow(square, square)
        } else {
            self.b.ins().umul_overflow(square, square)
        };
        let again = self.b.create_block();
        self.b
            .ins()
            .brif(square_overflowed, overflow, &[], again, &[]);

        self.b.switch_to_block(again);
        self.b.ins().jump(
            header,
            &[
                codegen::ir::BlockArg::Value(next_accumulator),
                codegen::ir::BlockArg::Value(next_square),
                codegen::ir::BlockArg::Value(next_remaining),
            ],
        );

        self.b.switch_to_block(overflow);
        self.raise_arithmetic_error(inst, b"Integer exponentiation overflowed")?;

        self.b.switch_to_block(done);
        let value = self.b.block_params(done)[0];
        Ok((value, done))
    }

    /// The branch shared by every overflow row: throw where `overflowed` is
    /// set, otherwise carry on in a fresh block with `value`.
    ///
    /// `value` is computed *before* the branch on purpose. The overflowing
    /// result is a well-defined wrapped integer that nothing then reads, and
    /// the alternative — computing it on the not-taken side — would put the
    /// arithmetic and the flag it produces in two different blocks, which is
    /// not a shape `sadd_overflow` can take.
    fn emit_overflow_guard(
        &mut self,
        inst: &Inst,
        value: Value,
        overflowed: Value,
        message: &[u8],
    ) -> Result<(Value, Block), CodegenError> {
        let raise = self.b.create_block();
        let cont = self.b.create_block();
        self.b.ins().brif(overflowed, raise, &[], cont, &[]);

        self.b.switch_to_block(raise);
        self.raise_arithmetic_error(inst, message)?;

        self.b.switch_to_block(cont);
        Ok((value, cont))
    }

    /// Raise `ArithmeticError` inline and leave the current block
    /// on [`nvs_ir::ir::Inst::on_error`]'s edge.
    ///
    /// Every arithmetic throw in this file goes through here — the zero
    /// divisors and the overflow rows — and none of them goes through a
    /// helper's `Fault`, which could only ever name `RuntimeError`. The
    /// exception is built by [`nvs_runtime::nvs_raise_new`] from a descriptor
    /// address relocated in, see [`crate::Classes`].
    ///
    /// Where it says it happened is [`nvs_ir::ir::Inst::raise_site`], baked
    /// here — in the cold block, beside the message bytes — rather than
    /// materialized beside the arithmetic itself, so the path that does not
    /// throw spends no instruction on it
    /// (`rule:errors/throw-is-not-slower`) and the exception still names its
    /// site (`rule:errors/a-record-names-where-it-was-produced`).
    ///
    /// The caller has already switched to the block this terminates, and must
    /// switch to its own continuation afterwards.
    fn raise_arithmetic_error(&mut self, inst: &Inst, message: &[u8]) -> Result<(), CodegenError> {
        let desc = self.class_desc_const("ArithmeticError")?;
        let (text, len) = self.emit_bytes(message)?;
        let site = match &inst.raise_site {
            Some(source) => self.site_carrier(source, site_bytes(source))?,
            None => self.b.ins().iconst(types::I64, 0),
        };
        let callee = self.runtime_ref("nvs_raise_new", RuntimeSig::RaiseNew)?;
        self.b
            .ins()
            .call(callee, &[self.ctx_p, desc, text, len, site]);
        let status = self.b.ins().iconst(types::I32, i64::from(THROWN));
        match inst.on_error {
            Some(landing) => {
                let target = self.block(landing)?;
                self.b
                    .ins()
                    .jump(target, &[codegen::ir::BlockArg::Value(status)]);
            }
            // The same internal-consistency check `Self::emit_status_check`
            // makes, for the same reason: `nvs_ir::lower` emits every one of
            // these instructions through `emit_fallible`.
            None => {
                return Err(internal("an arithmetic throw with no error edge"));
            }
        }
        Ok(())
    }

    fn emit_unop(
        &mut self,
        cur: Block,
        inst: &Inst,
        op: UnOp,
        operand: ValueId,
    ) -> Result<(Value, Block), CodegenError> {
        let (v, ty) = self.value(operand)?;
        // `-i64::MIN` is the one `int` with no negation, and every non-zero
        // `uint` is a `uint` with none, so `rule:types/arithmetic`'s overflow throw
        // reaches this row too — spelled as `0 - v` because that is exactly
        // what a negation is and `ssub_overflow` already answers it.
        if matches!(op, UnOp::Neg) && matches!(ty, Ty::Int | Ty::Uint) {
            let zero = self.b.ins().iconst(types::I64, 0);
            let (value, overflowed) = if matches!(ty, Ty::Int) {
                self.b.ins().ssub_overflow(zero, v)
            } else {
                self.b.ins().usub_overflow(zero, v)
            };
            return self.emit_overflow_guard(
                inst,
                value,
                overflowed,
                b"Integer negation overflowed",
            );
        }
        let value = match (op, ty) {
            (UnOp::Neg, Ty::Float) => self.b.ins().fneg(v),
            // Total over both integer representations — every 64-bit pattern
            // is a value of each — so `~` needs none of the guard the
            // negation above does.
            (UnOp::BitNot, Ty::Int | Ty::Uint) => self.b.ins().bnot(v),
            (UnOp::Not, Ty::Bool) => {
                let zero = self.b.ins().iconst(types::I8, 0);
                self.b.ins().icmp(IntCC::Equal, v, zero)
            }
            // An internal-consistency check with no reachable target left, and
            // the roster is the rows above plus the checked negation ahead of
            // them. `!` arrives only over a
            // `Ty::Bool`, `rule:expressions/truthy-positions`'s truthy table having already answered one
            // whatever the operand's own type was, and `-` and `~` arrive only
            // over the numeric representations `rule:types/arithmetic` tabulates, because
            // `nvs_types::expr::operators::reject_unary_arith_operand` refuses
            // every other operand where it is written (`E0705`, and `E0706` for
            // the `float`/`decimal` pair `~` leaves out). Unary `+` never
            // reaches an instruction at all — it is the identity over every
            // numeric type, so `nvs-ir` returns the operand itself.
            //
            // `Ty::Decimal` and `Ty::Tagged` never arrive: a `decimal`
            // negation is `Helper::DecimalNeg`, and a tagged operand's `-` and
            // `~` are the `Helper::ValueNeg` pair, chosen from the operand's
            // runtime tag in `nvs-ir` rather than from a representation it does
            // not have. What is left is `Self::emit_binop`'s residue exactly,
            // including why a `void` call is not quite like the rest of it:
            // `ClassDesc` and `Ref` are representations no source expression
            // has, while a `void` call *is* one and is refused where it is
            // written instead — `E0718` covers the unary prefixes, unary
            // `+` among them, by the same rule and the same code.
            (op, ty) => {
                return Err(internal(&format!(
                    "the unary operator {op:?} over representation {ty:?}"
                )));
            }
        };
        Ok((value, cur))
    }

    /// One runtime helper call, in `rule:errors/propagation`'s shape: the arguments
    /// materialized into a stack slot of 16-byte [`nvs_runtime::Value`]s, a
    /// second slot for the result, and the status check after.
    ///
    /// `sig` is [`RuntimeSig::Helper`] for every row of the table but the two
    /// variadic ones. [`RuntimeSig::HelperVariadic`] is the same call with the
    /// argument **count** passed beside the slot, which a helper needs when
    /// its arity is a property of the call site rather than of its own
    /// declaration — see `nvs_ir::Helper::CallCallable`.
    ///
    /// `label` is `Some` for a `Core` member's call, and puts
    /// `rule:testing/debug-probes`'s entry and exit probes around the call, as
    /// [`Self::emit_invoke_at`] does. A runtime helper is not a call the program
    /// wrote, so it passes `None`. A call through a `callable` is probed inside
    /// `nvs_runtime::call_callable`, because a `Core` member calls a callback
    /// on that same path.
    /// A helper whose operand is a known scalar, emitted as native
    /// instructions where that is exact, or `None` for every other helper.
    ///
    /// **Truthiness** of an `int`, a `uint` or a `float` is one compare and
    /// calls nothing. `fcmp ne` is true for a NaN and false for `-0.0`, which
    /// is `nvs_runtime`'s `nvs_float_truthy` row.
    ///
    /// **A widening** — `int` to `uint`, `uint` to `int`, either to `float` —
    /// tests the range inline and converts. Outside the range it calls the
    /// helper, so the error a program sees has one source
    /// (`rule:errors/helper-abi`). An operand that is a constant in range
    /// emits no call at all.
    fn emit_inline_helper(
        &mut self,
        inst: &Inst,
        helper: Helper,
        args: &[ValueId],
    ) -> Result<Option<Block>, CodegenError> {
        /// `f64` represents every integer up to this magnitude exactly, and
        /// `nvs_runtime`'s conversion rows refuse anything past it.
        const F64_EXACT_INT_LIMIT: i64 = 1 << 53;

        let [operand] = args else {
            return Ok(None);
        };
        match helper {
            Helper::IntTruthy | Helper::UintTruthy => {
                let (x, _) = self.value(*operand)?;
                let truthy = self.b.ins().icmp_imm_s(IntCC::NotEqual, x, 0);
                self.define(inst, truthy)?;
                Ok(Some(self.current_block()?))
            }
            Helper::FloatTruthy => {
                let (x, _) = self.value(*operand)?;
                let zero = self.b.ins().f64const(0.0);
                let truthy = self.b.ins().fcmp(FloatCC::NotEqual, x, zero);
                self.define(inst, truthy)?;
                Ok(Some(self.current_block()?))
            }
            Helper::IntToUint | Helper::UintToInt | Helper::IntToFloat | Helper::UintToFloat => {
                let (x, _) = self.value(*operand)?;
                // Whether `x` is in range, as a constant when it is one.
                let known = self.iconst_of(x).map(|c| match helper {
                    Helper::IntToUint | Helper::UintToInt => c >= 0,
                    Helper::IntToFloat => c.unsigned_abs() <= F64_EXACT_INT_LIMIT.cast_unsigned(),
                    _ => c.cast_unsigned() <= F64_EXACT_INT_LIMIT.cast_unsigned(),
                });
                if known == Some(false) {
                    // The helper throws, and the inline path would be dead.
                    return Ok(None);
                }
                let result_ty = if matches!(helper, Helper::IntToFloat | Helper::UintToFloat) {
                    types::F64
                } else {
                    types::I64
                };
                let convert = |b: &mut FunctionBuilder<'_>| match helper {
                    Helper::IntToFloat => b.ins().fcvt_from_sint(types::F64, x),
                    Helper::UintToFloat => b.ins().fcvt_from_uint(types::F64, x),
                    // The same 64 bits, read with the other sign.
                    _ => x,
                };
                if known == Some(true) {
                    let value = convert(&mut self.b);
                    self.define(inst, value)?;
                    return Ok(Some(self.current_block()?));
                }
                let in_range = match helper {
                    // A signed `x >= 0` is `x <= i64::MAX` read unsigned, so
                    // both integer rows test the sign bit.
                    Helper::IntToUint | Helper::UintToInt => {
                        self.b
                            .ins()
                            .icmp_imm_s(IntCC::SignedGreaterThanOrEqual, x, 0)
                    }
                    // `-L <= x <= L` is `x + L <= 2L` read unsigned, and the
                    // add wraps every `x` outside it past `2L`.
                    Helper::IntToFloat => {
                        let shifted = self.b.ins().iadd_imm_s(x, F64_EXACT_INT_LIMIT);
                        self.b.ins().icmp_imm_s(
                            IntCC::UnsignedLessThanOrEqual,
                            shifted,
                            2 * F64_EXACT_INT_LIMIT,
                        )
                    }
                    _ => self.b.ins().icmp_imm_s(
                        IntCC::UnsignedLessThanOrEqual,
                        x,
                        F64_EXACT_INT_LIMIT,
                    ),
                };
                let fast = self.b.create_block();
                let slow = self.b.create_block();
                let merge = self.b.create_block();
                let result = self.b.append_block_param(merge, result_ty);
                self.b.ins().brif(in_range, fast, &[], slow, &[]);

                self.b.switch_to_block(fast);
                let value = convert(&mut self.b);
                self.b
                    .ins()
                    .jump(merge, &[codegen::ir::BlockArg::Value(value)]);

                self.b.switch_to_block(slow);
                let symbol = helper_symbol(helper)?;
                self.emit_helper(slow, inst, symbol, args, RuntimeSig::Helper, None, 0)?;
                let defined = inst
                    .result
                    .ok_or_else(|| internal("a widening with no result"))?;
                let (value, _) = self.value(defined)?;
                self.b
                    .ins()
                    .jump(merge, &[codegen::ir::BlockArg::Value(value)]);

                self.b.switch_to_block(merge);
                self.define(inst, result)?;
                Ok(Some(merge))
            }
            _ => Ok(None),
        }
    }

    /// The block instructions are being appended to.
    fn current_block(&self) -> Result<Block, CodegenError> {
        self.b
            .current_block()
            .ok_or_else(|| internal("an instruction emitted outside a block"))
    }

    /// `value`'s immediate, when an `iconst` defines it.
    fn iconst_of(&self, value: Value) -> Option<i64> {
        let codegen::ir::ValueDef::Result(def, _) = self.b.func.dfg.value_def(value) else {
            return None;
        };
        match self.b.func.dfg.insts[def] {
            codegen::ir::InstructionData::UnaryImm {
                opcode: codegen::ir::Opcode::Iconst,
                imm,
            } => Some(imm.bits()),
            _ => None,
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "`proven` is the `CoreCall` mask and is 0 for every other \
                  caller; a struct would buy the four call sites nothing"
    )]
    fn emit_helper(
        &mut self,
        cur: Block,
        inst: &Inst,
        symbol: &'static str,
        args: &[ValueId],
        sig: RuntimeSig,
        label: Option<&str>,
        proven: u32,
    ) -> Result<Block, CodegenError> {
        // A helper reads its own arity and is told no count, so a shorter list
        // would make it read past the slots written below.
        if !matches!(sig, RuntimeSig::HelperVariadic) {
            let arity = nvs_stdlib::arity_of(symbol);
            if arity != Some(args.len()) {
                return Err(internal(&format!(
                    "a call of `{symbol}` has {} arguments, and the helper reads {arity:?}",
                    args.len()
                )));
            }
        }
        let label = match label {
            Some(label) => {
                let label = self.emit_bytes(label.as_bytes())?;
                self.emit_call_probe("nvs_probe_call_enter", RuntimeSig::ProbeCall, label, None)?;
                Some(label)
            }
            None => None,
        };
        let count =
            i32::try_from(args.len()).map_err(|_| internal("a helper call past i32 args"))?;
        let args_p = if args.is_empty() {
            // `nvs_runtime::run_helper` reads no argument slice at arity zero,
            // and splits that case out precisely so a null pointer is legal.
            self.b.ins().iconst(types::I64, 0)
        } else {
            let slot = self.b.create_sized_stack_slot(StackSlotData::new(
                StackSlotKind::ExplicitSlot,
                (count * VALUE_SIZE).cast_unsigned(),
                VALUE_ALIGN_SHIFT,
            ));
            let base = self.b.ins().stack_addr(types::I64, slot, 0);
            for (index, arg) in args.iter().enumerate() {
                let (value, ty) = self.value(*arg)?;
                let offset = i32::try_from(index)
                    .map_err(|_| internal("a helper call past i32 args"))?
                    * VALUE_SIZE;
                // `nvs_ir::InstKind::CoreCall`'s `proven` mask: a callback
                // the checker proved carries the mark in its slot's tag word.
                let marked = u32::try_from(index)
                    .ok()
                    .and_then(|at| proven.checked_shr(at))
                    .is_some_and(|bits| bits & 1 == 1);
                if marked && ty == Ty::Object {
                    self.store_proven_callable(base, offset, value)?;
                } else {
                    self.store_value(base, offset, value, ty)?;
                }
            }
            base
        };

        let out_slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            VALUE_SIZE.cast_unsigned(),
            VALUE_ALIGN_SHIFT,
        ));
        let out_p = self.b.ins().stack_addr(types::I64, out_slot, 0);

        let callee = self.runtime_ref(symbol, sig)?;
        let hold = self.begin_lend_hold()?;
        let call = match sig {
            RuntimeSig::HelperVariadic => {
                let argc = self.b.ins().iconst(types::I64, i64::from(count));
                self.b
                    .ins()
                    .call(callee, &[self.ctx_p, args_p, argc, out_p])
            }
            _ => self.b.ins().call(callee, &[self.ctx_p, args_p, out_p]),
        };
        let status = self.b.inst_results(call)[0];
        self.end_lend_hold(hold)?;
        if let Some(label) = label {
            self.emit_call_probe(
                "nvs_probe_call_exit",
                RuntimeSig::ProbeCallExit,
                label,
                Some(status),
            )?;
        }
        let cont = self.emit_status_check(status, inst.on_error)?;

        // `Ty::Void` is filtered out for [`Self::emit_call`]'s reason: a helper
        // still writes its `out` slot, but nothing may *read* one — `void` has
        // no register representation at all (`crate::ty::clif_ty`).
        if let Some(ty) = inst.ty.filter(|ty| !matches!(ty, Ty::Void)) {
            let value = self.load_value(out_p, 0, ty)?;
            self.define(inst, value)?;
        }
        let _ = cur;
        Ok(cont)
    }

    /// A call into an extension: [`Self::emit_helper`]'s variadic call of
    /// `nvs_runtime::extension::nvs_extension_call`, with the export named in
    /// slot 0 as the immortal string `class::method` and the arguments after
    /// it. `nvs_runtime::extension`'s module doc owns why one helper with the
    /// export named is the trampoline.
    fn emit_extension_call(
        &mut self,
        inst: &Inst,
        class: &str,
        method: &str,
        args: &[ValueId],
    ) -> Result<Block, CodegenError> {
        let count = i32::try_from(args.len() + 1)
            .map_err(|_| internal("an extension call past i32 args"))?;
        let slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            (count * VALUE_SIZE).cast_unsigned(),
            VALUE_ALIGN_SHIFT,
        ));
        let base = self.b.ins().stack_addr(types::I64, slot, 0);
        let export = self.emit_immortal_str(format!("{class}::{method}").as_bytes())?;
        self.store_value(base, 0, export, Ty::Str)?;
        for (index, arg) in args.iter().enumerate() {
            let (value, ty) = self.value(*arg)?;
            let offset = i32::try_from(index + 1)
                .map_err(|_| internal("an extension call past i32 args"))?
                * VALUE_SIZE;
            self.store_value(base, offset, value, ty)?;
        }

        let out_slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            VALUE_SIZE.cast_unsigned(),
            VALUE_ALIGN_SHIFT,
        ));
        let out_p = self.b.ins().stack_addr(types::I64, out_slot, 0);
        let callee = self.runtime_ref("nvs_extension_call", RuntimeSig::HelperVariadic)?;
        let argc = self.b.ins().iconst(types::I64, i64::from(count));
        let call = self.b.ins().call(callee, &[self.ctx_p, base, argc, out_p]);
        let status = self.b.inst_results(call)[0];
        let cont = self.emit_status_check(status, inst.on_error)?;
        if let Some(ty) = inst.ty.filter(|ty| !matches!(ty, Ty::Void)) {
            let value = self.load_value(out_p, 0, ty)?;
            self.define(inst, value)?;
        }
        Ok(cont)
    }

    /// One Novis-level call, in `rule:errors/propagation`'s shape.
    ///
    /// Structurally identical to [`Self::emit_helper`] — arguments
    /// materialized into a stack slot of 16-byte [`nvs_runtime::Value`]s, a
    /// second slot for the result, the compare-and-branch on the returned
    /// status — and deliberately so: `rule:errors/propagation` makes one calling convention
    /// normative for *every* call, so a runtime helper and a compiled Novis
    /// method differ here only in which `FuncRef` is called.
    ///
    /// # The receiver slot
    ///
    /// `nvs_ir::lower::lower_method` gives every lowered method an implicit
    /// receiver at parameter index 0, whether or not its body reads `$this`
    /// (see `Function::params`' own doc comment). So argument slot 0 always
    /// exists: an instance call stores its receiver there like any other
    /// argument, and a static call — which has no receiver value at all —
    /// fills it with `null`.
    ///
    /// Ownership follows the same convention every argument does: the caller
    /// retains an aliasing receiver and the callee releases it at scope exit.
    /// `nvs_ir::lower`'s `MethodCall` arm inserts that retain, so nothing here
    /// does.
    fn emit_call(
        &mut self,
        cur: Block,
        inst: &Inst,
        target: &str,
        receiver: Option<ValueId>,
        args: &[ValueId],
    ) -> Result<Block, CodegenError> {
        let receiver = receiver.map(|id| self.value(id)).transpose()?;
        let (cont, out_p) = self.emit_invoke(inst, target, receiver, args)?;
        if let Some(ty) = inst.ty.filter(|ty| !matches!(ty, Ty::Void)) {
            let value = self.load_value(out_p, 0, ty)?;
            self.define(inst, value)?;
        }
        let _ = cur;
        Ok(cont)
    }

    /// `static::method(...)`: look the method up on the late-static-binding
    /// class, then call whatever came back through the ordinary `rule:errors/propagation`
    /// signature.
    ///
    /// The lookup is one call to `nvs_runtime::nvs_class_method` with the
    /// statically resolved target's own address as the fallback, so there is
    /// no branch and no null to guard — see that helper's docs. Everything
    /// after it (both probes, the argument slots, the status check, the
    /// landing block) is [`Self::emit_invoke`]'s, unchanged: an indirect call
    /// differs from a direct one only in where the callee comes from.
    ///
    /// Unlike [`Self::emit_call`] this takes no current block: it has no use
    /// for one, and the argument budget is already full.
    fn emit_call_virtual(
        &mut self,
        inst: &Inst,
        lsb: ValueId,
        method: &str,
        fallback: Option<&str>,
        receiver: Option<ValueId>,
        args: &[ValueId],
    ) -> Result<Block, CodegenError> {
        let (lsb, _) = self.value(lsb)?;
        let callee = self.method_address(lsb, method, fallback)?;
        let receiver = receiver.map(|id| self.value(id)).transpose()?;
        let receiver = match receiver {
            Some(pair) => Some(pair),
            // A `static` target's slot 0 is the called class itself — the same
            // value the lookup dispatched on. See
            // `nvs_ir::ir::InstKind::CallVirtual`.
            None => Some((lsb, Ty::ClassDesc)),
        };
        // The probe label names the *call site*, which for a bodiless target
        // is the declaration it resolved to.
        let label = fallback.unwrap_or(method).to_owned();
        let (cont, out_p) =
            self.emit_invoke_at(inst, Callee::Indirect(callee), &label, receiver, args, None)?;
        if let Some(ty) = inst.ty.filter(|ty| !matches!(ty, Ty::Void)) {
            let value = self.load_value(out_p, 0, ty)?;
            self.define(inst, value)?;
        }
        Ok(cont)
    }

    /// The address `class` answers `method` with, falling back to the
    /// statically resolved `fallback` label's own address — or, when the
    /// resolved declaration has no body at all, to the floor
    /// [`nvs_runtime::bodiless_floor`] names for `method`. That is the native
    /// call a `Core` receiver of `Comparable` or `Parses` reaches, and
    /// [`nvs_runtime::nvs_abstract_method`] for every other method, whose
    /// whole job is to make that a reported `FATAL` instead of a jump through
    /// null.
    ///
    /// `fallback` is passed as a `func_addr` rather than resolved here: the
    /// unit is not finalized yet, so a compiled function has no address until
    /// Cranelift relocates one in.
    fn method_address(
        &mut self,
        class: Value,
        method: &str,
        fallback: Option<&str>,
    ) -> Result<Value, CodegenError> {
        let (name, len) = self.emit_bytes(method.as_bytes())?;
        let fallback = match fallback {
            Some(label) if self.through_table => self.table_function(label)?,
            Some(label) => {
                let target = self.callee_ref(label)?;
                self.b.ins().func_addr(types::I64, target)
            }
            None => {
                let target =
                    self.runtime_ref(nvs_runtime::bodiless_floor(method), RuntimeSig::Helper)?;
                self.b.ins().func_addr(types::I64, target)
            }
        };
        let lookup = self.runtime_ref("nvs_class_method", RuntimeSig::ClassMethod)?;
        let call = self.b.ins().call(lookup, &[class, name, len, fallback]);
        Ok(self.b.inst_results(call)[0])
    }

    /// The class descriptor address for a label named in the IR, as a
    /// relocation — see [`crate::Classes`] for why it is not an immediate.
    fn class_desc_const(&mut self, class: &str) -> Result<Value, CodegenError> {
        if self.classes.desc(class).is_none() {
            // A `Core` class's descriptor lives for the process and never moves,
            // so it is a direct import, never a call-table slot: a lowered class
            // query row is one (`rule:programs/classes`).
            if nvs_stdlib::class_descriptors()
                .into_iter()
                .any(|(core, _)| core == class)
            {
                return self.desc_import(class);
            }
            return Err(CodegenError::Unsupported(format!(
                "a reference to class `{class}`, which this unit declares no descriptor for"
            )));
        }
        self.class_desc_value(class)
    }

    /// One descriptor address as a `symbol_value` against the import
    /// [`crate::class_desc_symbol`] names, never through the call table: a
    /// `Core` class's, which every builder resolves to the address `nvs_stdlib`
    /// leaked it at, and [`Self::class_desc_value`]'s outside the table.
    fn desc_import(&mut self, class: &str) -> Result<Value, CodegenError> {
        if let Some(global) = self.desc_globals.get(class) {
            return Ok(self.b.ins().symbol_value(types::I64, *global));
        }
        let data = self.class_desc_data(class)?;
        let global = self.module.declare_data_in_func(data, self.b.func);
        clear_colocated(self.b.func, global);
        self.desc_globals.insert(class.to_owned(), global);
        Ok(self.b.ins().symbol_value(types::I64, global))
    }

    /// One descriptor address, as a `symbol_value` against the imported symbol
    /// [`crate::class_desc_symbol`] names.
    ///
    /// The import is what carries the relocation: an address this unit
    /// *defined* would be resolved at emit time and leave no record, which is
    /// exactly the record `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`'s object payload needs. The declaration
    /// is idempotent — `cranelift-module` merges a repeated one — so every
    /// site that wants a descriptor calls this, and the `GlobalValue` is
    /// cached per function the way [`Self::callee_ref`] caches an import.
    ///
    /// The caller checks that the unit declares the class. This does not: it
    /// is reached from lowerings whose refusals name different things, and a
    /// symbol name is derivable either way.
    fn class_desc_value(&mut self, class: &str) -> Result<Value, CodegenError> {
        if self.through_table {
            return self.table_value(crate::table_slot_symbol(&crate::class_desc_symbol(class)));
        }
        self.desc_import(class)
    }

    /// The imported data object one descriptor's address arrives through —
    /// [`Self::class_desc_value`]'s declaration half, shared with
    /// [`Self::emit_const_markup`], whose relocation is written into another
    /// data object and so names the `DataId` rather than a value.
    ///
    /// The declaration is idempotent: `cranelift-module` merges a repeat, so
    /// every site that wants a descriptor asks for it here.
    fn class_desc_data(&mut self, class: &str) -> Result<DataId, CodegenError> {
        let name = crate::class_desc_symbol(class);
        self.module
            .declare_data(&name, Linkage::Import, false, false)
            .map_err(|source| CodegenError::Cranelift {
                function: self.f.name.to_string(),
                source: Box::new(source),
            })
    }

    /// The `nvs_runtime::ShapeCodec` address a call site's written shape
    /// carries, as a relocation — [`Self::class_desc_const`]'s twin, and a
    /// relocation for that method's reason exactly.
    ///
    /// `None` is a call whose type argument named a class rather than a shape,
    /// and it is the zero word: `nvs_runtime::Value::as_shape_codec` reads that
    /// as "no contract here", which is what a class's own descriptor already
    /// answers for.
    fn shape_codec_const(&mut self, shape: Option<&str>) -> Result<Value, CodegenError> {
        let Some(key) = shape else {
            return Ok(self.b.ins().iconst(types::I64, 0));
        };
        if !self.classes.defines_shape_codec(key) {
            return Err(CodegenError::Unsupported(format!(
                "a reference to the wire contract `{key}`, which this unit defines no shape \
                 codec for"
            )));
        }
        if self.through_table {
            return self.table_value(crate::table_slot_symbol(&crate::shape_codec_symbol(key)));
        }
        if let Some(global) = self.codec_globals.get(key) {
            return Ok(self.b.ins().symbol_value(types::I64, *global));
        }
        let name = crate::shape_codec_symbol(key);
        let data = self
            .module
            .declare_data(&name, Linkage::Import, false, false)
            .map_err(|source| CodegenError::Cranelift {
                function: self.f.name.to_string(),
                source: Box::new(source),
            })?;
        let global = self.module.declare_data_in_func(data, self.b.func);
        clear_colocated(self.b.func, global);
        self.codec_globals.insert(key.to_owned(), global);
        Ok(self.b.ins().symbol_value(types::I64, global))
    }

    /// The call itself, shared by [`Self::emit_call`] and the constructor
    /// invocation inside [`Self::emit_new`]: arguments materialized, both
    /// probes emitted, the status checked. Returns the block execution
    /// continues in and the `out` slot the callee wrote its result into —
    /// which caller decides what to do with, since `new`'s own result is the
    /// instance rather than anything the constructor returned.
    fn emit_invoke(
        &mut self,
        inst: &Inst,
        target: &str,
        receiver: Option<(Value, Ty)>,
        args: &[ValueId],
    ) -> Result<(Block, Value), CodegenError> {
        let callee = self.callee(target)?;
        self.emit_invoke_at(inst, callee, target, receiver, args, None)
    }

    /// How a call reaches the unit's function `target`: a direct call, or under
    /// [`Self::through_table`] an indirect one through the address the program
    /// version's call table holds ([`Self::table_value`]).
    fn callee(&mut self, target: &str) -> Result<Callee, CodegenError> {
        if self.through_table {
            return Ok(Callee::Indirect(self.table_function(target)?));
        }
        Ok(Callee::Direct(self.callee_ref(target)?))
    }

    /// The address of the unit's function `target`, loaded from the program
    /// version's call table.
    fn table_function(&mut self, target: &str) -> Result<Value, CodegenError> {
        if !self.classes.has_function(target) {
            return Err(CodegenError::UnknownTarget {
                caller: self.f.name.to_string(),
                target: target.to_owned(),
            });
        }
        self.table_value(crate::table_function_symbol(target))
    }

    /// The word the program version's call table holds at `slot`'s slot
    /// ([`crate::table_slot_symbol`]): one load of the table out of the
    /// context, the slot's byte offset as a relocation the placer writes, and
    /// one load of the word. The table is the version's and the offset is the
    /// same in every version, so the bytes of this code are too.
    fn table_value(&mut self, slot: String) -> Result<Value, CodegenError> {
        let global = if let Some(global) = self.slot_globals.get(&slot) {
            *global
        } else {
            let data = self
                .module
                .declare_data(&slot, Linkage::Import, false, false)
                .map_err(|source| CodegenError::Cranelift {
                    function: self.f.name.to_string(),
                    source: Box::new(source),
                })?;
            let global = self.module.declare_data_in_func(data, self.b.func);
            clear_colocated(self.b.func, global);
            self.slot_globals.insert(slot, global);
            global
        };
        let offset = self.b.ins().symbol_value(types::I64, global);
        let at = i32::try_from(nvs_runtime::CALLS_OFFSET)
            .unwrap_or_else(|_| unreachable!("the call table sits within the context's head"));
        let table = self.b.ins().load(types::I64, ctx_word(), self.ctx_p, at);
        let word = self.b.ins().iadd(table, offset);
        Ok(self.b.ins().load(types::I64, trusted(), word, 0))
    }

    /// [`Self::emit_invoke`]'s body, with the callee already decided — a
    /// `FuncRef` for a statically resolved target, or a code address for
    /// [`Self::emit_call_virtual`]'s runtime-resolved one. `label` is what the
    /// call probes report either way, which for a virtual call is the
    /// statically resolved target: the probe names the *call site*, and that
    /// is the only spelling of it a compile-time data section can hold.
    fn emit_invoke_at(
        &mut self,
        inst: &Inst,
        callee: Callee,
        label: &str,
        receiver: Option<(Value, Ty)>,
        args: &[ValueId],
        release_on_error: Option<Value>,
    ) -> Result<(Block, Value), CodegenError> {
        let label = self.emit_bytes(label.as_bytes())?;
        self.emit_call_probe("nvs_probe_call_enter", RuntimeSig::ProbeCall, label, None)?;

        // One slot per argument, plus the implicit receiver at index 0.
        let count =
            i32::try_from(args.len() + 1).map_err(|_| internal("a call past i32 arguments"))?;
        let slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            (count * VALUE_SIZE).cast_unsigned(),
            VALUE_ALIGN_SHIFT,
        ));
        let args_p = self.b.ins().stack_addr(types::I64, slot, 0);
        match receiver {
            Some((value, ty)) => self.store_value(args_p, 0, value, ty)?,
            None => self.store_tag_and_bits(args_p, 0, Tag::Null, None)?,
        }
        for (index, arg) in args.iter().enumerate() {
            let (value, ty) = self.value(*arg)?;
            let offset = i32::try_from(index + 1)
                .map_err(|_| internal("a call past i32 arguments"))?
                * VALUE_SIZE;
            self.store_value(args_p, offset, value, ty)?;
        }

        let out_slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            VALUE_SIZE.cast_unsigned(),
            VALUE_ALIGN_SHIFT,
        ));
        let out_p = self.b.ins().stack_addr(types::I64, out_slot, 0);

        let hold = self.begin_lend_hold()?;
        let call = match callee {
            Callee::Direct(func) => self.b.ins().call(func, &[self.ctx_p, args_p, out_p]),
            // An indirect call through `rule:errors/propagation`'s one signature — every
            // caller-side obligation above and below it is identical.
            Callee::Indirect(address) => {
                let sig = self.b.import_signature(self.sigs.helper.clone());
                self.b
                    .ins()
                    .call_indirect(sig, address, &[self.ctx_p, args_p, out_p])
            }
        };
        let status = self.b.inst_results(call)[0];
        self.end_lend_hold(hold)?;
        // Before the status check, so a thrown or `FATAL` exit is traced as it
        // happened rather than skipped along with the rest of the frame.
        self.emit_call_probe(
            "nvs_probe_call_exit",
            RuntimeSig::ProbeCallExit,
            label,
            Some(status),
        )?;
        let cont = self.emit_status_check_releasing(status, inst.on_error, release_on_error)?;
        Ok((cont, out_p))
    }

    /// `new Foo(...)`: allocate the instance, then invoke its resolved
    /// constructor on it.
    ///
    /// The IR bundles the two into one instruction
    /// (`nvs_ir::ir::InstKind::New`), so the ownership bookkeeping between
    /// them is this function's rather than lowering's:
    /// `nvs_object_new` returns the one reference the `New` *result* owns, and
    /// the constructor — an ordinary method whose frame releases every
    /// refcounted parameter at scope exit — needs a reference of its own. So
    /// the receiver is retained before the call, exactly the retain
    /// `nvs_ir::lower` inserts at an ordinary `$obj->m()` site.
    ///
    /// A constructor that throws leaves the `New` result's reference with no
    /// owner: the landing block was built before the result existed, so it
    /// cannot name it. The error edge therefore releases the object itself
    /// before it reaches the landing block.
    ///
    /// The descriptor address is a relocation against a named symbol: see
    /// [`crate::Classes`] for why it is not the immediate a JIT could bake in.
    ///
    /// `dynamic` is set for `nvs_ir::ir::InstKind::NewDynamic`, whose class is
    /// a run-time value. It allocates through
    /// [`Self::emit_new_dynamic_alloc`], which throws for a class with no
    /// instances. A `new` of a class written by name keeps `nvs_object_new`,
    /// because the checker already refused such a class there.
    fn emit_new(
        &mut self,
        cur: Block,
        inst: &Inst,
        desc: Value,
        ctor: Option<&str>,
        dynamic: bool,
        args: &[ValueId],
    ) -> Result<Block, CodegenError> {
        let (object, cur) = if dynamic {
            self.emit_new_dynamic_alloc(inst, desc, args)?
        } else {
            let callee = self.runtime_ref("nvs_object_new", RuntimeSig::PtrToPtr)?;
            let call = self.b.ins().call(callee, &[desc]);
            (self.b.inst_results(call)[0], cur)
        };
        self.define(inst, object)?;

        let Some(ctor) = ctor else {
            if dynamic {
                return self.emit_run_time_constructor(inst, desc, object);
            }
            // No constructor anywhere in the chain — `nvs_ir::lower` already
            // asserted the call site passed no arguments, so allocation is the
            // whole of `new`. Every slot is `null`, which `rule:classes/definite-property-initialization` makes
            // unobservable.
            return Ok(cur);
        };
        let retain = self.runtime_ref("nvs_object_retain", RuntimeSig::Refcount)?;
        self.b.ins().call(retain, &[object]);
        // `new Foo(...)` names a class, so its constructor is settled at
        // compile time and costs a direct call. Only `new static(...)`, whose
        // class is a run-time value, pays for a lookup — see
        // `nvs_runtime::nvs_class_method`.
        let callee = if dynamic {
            Callee::Indirect(self.method_address(desc, "constructor", Some(ctor))?)
        } else {
            self.callee(ctor)?
        };
        let (cont, _out) = self.emit_invoke_at(
            inst,
            callee,
            ctor,
            Some((object, Ty::Object)),
            args,
            Some(object),
        )?;
        Ok(cont)
    }

    /// The constructor call of a dynamic `new` whose static class declares no
    /// constructor. The class allocated may still declare one, and its
    /// properties are set there, so it is looked up and called where it exists.
    /// `nvs_types` refused every site where such a constructor has a parameter
    /// (`rule:classes/constructor-compatibility`), so the receiver is the whole
    /// argument list. Returns the block emission continues in. **What it
    /// spends:** one lookup and one branch.
    fn emit_run_time_constructor(
        &mut self,
        inst: &Inst,
        desc: Value,
        object: Value,
    ) -> Result<Block, CodegenError> {
        let (name, len) = self.emit_bytes(nvs_runtime::CONSTRUCTOR.as_bytes())?;
        let none = self.b.ins().iconst(types::I64, 0);
        let lookup = self.runtime_ref("nvs_class_method", RuntimeSig::ClassMethod)?;
        let call = self.b.ins().call(lookup, &[desc, name, len, none]);
        let address = self.b.inst_results(call)[0];

        let run = self.b.create_block();
        let done = self.b.create_block();
        self.b.ins().brif(address, run, &[], done, &[]);

        self.b.switch_to_block(run);
        let retain = self.runtime_ref("nvs_object_retain", RuntimeSig::Refcount)?;
        self.b.ins().call(retain, &[object]);
        let (cont, _out) = self.emit_invoke_at(
            inst,
            Callee::Indirect(address),
            nvs_runtime::CONSTRUCTOR,
            Some((object, Ty::Object)),
            &[],
            Some(object),
        )?;
        self.b.switch_to_block(cont);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
        Ok(done)
    }

    /// The allocation of a `new` whose class is known only at run time:
    /// `new $c()` over a `class<T>`, and `new static()`
    /// (`rule:types/class-reference-sites`).
    ///
    /// `nvs_runtime::nvs_object_new_dynamic` returns null and allocates
    /// nothing for a class with no instances. The null takes a cold block that
    /// calls `nvs_runtime::nvs_object_new_refused` and jumps to the
    /// instruction's landing block with the `LogicError` it threw. So a class
    /// reference never builds an `abstract` class or an interface, and the
    /// program can catch the error. Returns the object and the block emission
    /// continues in. **What it spends:** one byte load and one branch.
    ///
    /// `args` are the constructor's, and a constructor owns the arguments it
    /// is called with. The refused path calls none, and the landing block does
    /// not know them, so the cold block releases each one.
    fn emit_new_dynamic_alloc(
        &mut self,
        inst: &Inst,
        desc: Value,
        args: &[ValueId],
    ) -> Result<(Value, Block), CodegenError> {
        let Some(landing) = inst.on_error else {
            return Err(internal("a dynamic `new` with no error edge"));
        };
        let landing = self.block(landing)?;
        let callee = self.runtime_ref("nvs_object_new_dynamic", RuntimeSig::PtrToPtr)?;
        let call = self.b.ins().call(callee, &[desc]);
        let object = self.b.inst_results(call)[0];

        let refused = self.b.create_block();
        self.b.set_cold_block(refused);
        let cont = self.b.create_block();
        self.b.ins().brif(object, cont, &[], refused, &[]);

        self.b.switch_to_block(refused);
        let slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            (2 * VALUE_SIZE).cast_unsigned(),
            VALUE_ALIGN_SHIFT,
        ));
        let args_p = self.b.ins().stack_addr(types::I64, slot, 0);
        self.store_value(args_p, 0, desc, Ty::ClassDesc)?;
        let out_p = self.b.ins().stack_addr(types::I64, slot, VALUE_SIZE);
        let throw = self.runtime_ref("nvs_object_new_refused", RuntimeSig::Helper)?;
        let call = self.b.ins().call(throw, &[self.ctx_p, args_p, out_p]);
        let status = self.b.inst_results(call)[0];
        for arg in args {
            let (value, ty) = self.value(*arg)?;
            if ty.is_refcounted() && !self.immortal_literals.contains(&arg.index()) {
                self.emit_release_call(value, ty)?;
            }
        }
        let args = [codegen::ir::BlockArg::Value(status)];
        self.b.ins().jump(landing, &args);

        self.b.switch_to_block(cont);
        Ok((object, cont))
    }

    /// [`nvs_ir::ir::InstKind::ClassDescIn`] — `rule:types/class-reference`'s checked rows
    /// into a `class<T>`, as a **branch-free chain** over
    /// [`Classes::conforming_to`]'s closed set.
    ///
    /// One compare per candidate, and which compare is read off the subject's
    /// own representation, the way [`Self::emit_class_test`] reads its own: a
    /// `string` is a *content* comparison through `nvs_runtime::nvs_str_eq` —
    /// the same call `==` on a `string` makes, and for `rule:expressions/equality-semantics`'s reason —
    /// while a descriptor is an *identity* one, a descriptor's address being
    /// its identity (`nvs_runtime::object`).
    ///
    /// `select` rather than a branch per candidate: every arm is a single
    /// materialized address ([`Self::class_desc_value`]),
    /// so there is nothing a branch would guard and no block to build, and the
    /// miss falls out for free as the zero the chain starts from.
    /// `nvs_ir::lower` turns that zero into `rule:types/conversion`'s throw.
    fn emit_class_desc_in(&mut self, subject: ValueId, base: &str) -> Result<Value, CodegenError> {
        let (subject, subject_ty) = self.value(subject)?;
        let candidates = self.classes.conforming_to(base);
        let mut answer = self.b.ins().iconst(types::I64, 0);
        for (label, _) in candidates {
            let candidate = self.class_desc_value(label)?;
            let hit = match subject_ty {
                Ty::Str => {
                    let name = self.emit_immortal_str(label.as_bytes())?;
                    let callee = self.runtime_ref("nvs_str_eq", RuntimeSig::PtrEq)?;
                    let call = self.b.ins().call(callee, &[subject, name]);
                    self.b.inst_results(call)[0]
                }
                Ty::ClassDesc => self.b.ins().icmp(IntCC::Equal, subject, candidate),
                // A `mixed` subject reads its tag. A class value matches by
                // its address, and a string by its content, as the two rows
                // above do. A subject that is not a string passes the
                // candidate's own name to `nvs_str_eq`, so the call never
                // reads a payload of another type, and its answer is masked.
                Ty::Tagged => {
                    let (tag_word, bits) = self.split_tagged(subject);
                    let tag = self.b.ins().band_imm_u(tag_word, 0xff);
                    let is_class =
                        self.b
                            .ins()
                            .icmp_imm_u(IntCC::Equal, tag, i64::from(Tag::Class as u8));
                    let same = self.b.ins().icmp(IntCC::Equal, bits, candidate);
                    let class_hit = self.b.ins().band(is_class, same);
                    let is_str =
                        self.b
                            .ins()
                            .icmp_imm_u(IntCC::Equal, tag, i64::from(Tag::Str as u8));
                    let name = self.emit_immortal_str(label.as_bytes())?;
                    let text = self.b.ins().select(is_str, bits, name);
                    let callee = self.runtime_ref("nvs_str_eq", RuntimeSig::PtrEq)?;
                    let call = self.b.ins().call(callee, &[text, name]);
                    let equal = self.b.inst_results(call)[0];
                    let str_hit = self.b.ins().band(is_str, equal);
                    self.b.ins().bor(class_hit, str_hit)
                }
                _ => {
                    return Err(internal(
                        "a class reference built from neither a string, a descriptor nor a mixed",
                    ));
                }
            };
            answer = self.b.ins().select(hit, candidate, answer);
        }
        Ok(answer)
    }

    /// `$x is C` and `rule:types/type-test`'s value arm `$x is $cls` — the same
    /// runtime call either way, differing only in where the descriptor comes
    /// from: a relocation against the written class's descriptor symbol
    /// ([`Self::class_desc_value`]), or the [`Ty::ClassDesc`] the class
    /// reference already holds. See
    /// [`nvs_ir::ir::TestedClass`].
    ///
    /// The descriptor address is baked in exactly the way [`Self::emit_new`]
    /// bakes the allocated class's, and nothing is retained: the receiver is
    /// only read, the way a `FieldGet` reads its own.
    ///
    /// **The entry point is picked by the subject's representation.** A proven
    /// [`Ty::Object`] passes its bare pointer and pays nothing new. A
    /// [`Ty::Tagged`] — a `mixed`, or a `?Box` no test narrowed, which is the
    /// shape this test exists to interrogate — goes through
    /// [`Self::materialize_receiver`] and `nvs_value_is_class`, which reads
    /// the tag and answers `false` for anything that is not an object. Two
    /// stores, on the only path that needs them; the branch is here rather
    /// than in the runtime because the proven case is the common one and it
    /// already had a pointer in hand.
    fn emit_class_test(
        &mut self,
        value: ValueId,
        class: &TestedClass,
    ) -> Result<Value, CodegenError> {
        let desc = match class {
            TestedClass::Named(class) => {
                // A `Core` class's descriptor is the process's rather than this
                // unit's (`nvs_stdlib::class_descriptors`), so the unit declares
                // no row for it and the symbol below is an import resolved
                // against [`crate::core_desc_symbols`] — the same relocation a
                // folded `` html`…` `` constant already carries.
                // `nvs_types::expr::testable_core_class` is the roster of names
                // one of the two tables answers for, and a written `is` against
                // any other `Core` name is settled before this crate sees it:
                // folded by the checker, or lowered as `nvs-ir`'s
                // never-matching row. Every label that arrives here is a
                // rendered `QName` the checker resolved — a `catch` clause's
                // included, which
                // `nvs_ir::lower::exception::caught_class_label` reads back out
                // of the typed-expression table — so a label with no descriptor
                // is a unit assembled without one, never a spelling this crate
                // failed to resolve. That makes it
                // [`CodegenError::Internal`]'s question rather than
                // [`CodegenError::Unsupported`]'s, whose sites are the
                // inventory of shapes the language still refuses; and it stays
                // an error return rather than an assertion, so a unit built
                // wrong is reported the way every other backend failure is
                // instead of taking the process down with it.
                if self.classes.desc(class).is_none() && !nvs_stdlib::class_has_descriptor(class) {
                    return Err(CodegenError::Internal(format!(
                        "`is {class}` reached codegen in a unit that declares no descriptor for the class"
                    )));
                }
                self.class_desc_value(class)?
            }
            // The checked build's test passes a class with no descriptor
            // instead of failing the unit: what it tests is the lowering, and
            // a class only an extension declares has nothing to compare with.
            TestedClass::IfDeclared(class) => {
                if self.classes.desc(class).is_none() && !nvs_stdlib::class_has_descriptor(class) {
                    return Ok(self.b.ins().iconst(types::I8, 1));
                }
                self.class_desc_value(class)?
            }
            TestedClass::Descriptor(desc) => self.value(*desc)?.0,
        };
        let (bare, subject_ty) = self.value(value)?;
        if matches!(subject_ty, Ty::Tagged) {
            let subject = self.materialize_receiver(value)?;
            let callee = self.runtime_ref("nvs_value_is_class", RuntimeSig::ClassTest)?;
            let call = self.b.ins().call(callee, &[subject, desc]);
            return Ok(self.b.inst_results(call)[0]);
        }
        // An object of exactly the tested class is the common case, and its
        // class word answers it. A subclass calls the helper, which walks the
        // parents.
        let offset = i32::try_from(nvs_runtime::OBJ_CLASS_OFFSET)
            .map_err(|_| internal("a class-pointer offset past i32"))?;
        let own = self.b.ins().load(types::I64, trusted(), bare, offset);
        let same = self.b.ins().icmp(IntCC::Equal, own, desc);
        let walk = self.b.create_block();
        let merge = self.b.create_block();
        let result = self.b.append_block_param(merge, types::I8);
        let yes = self.b.ins().iconst(types::I8, 1);
        self.b
            .ins()
            .brif(same, merge, &[codegen::ir::BlockArg::Value(yes)], walk, &[]);
        self.b.switch_to_block(walk);
        let callee = self.runtime_ref("nvs_object_is_class", RuntimeSig::ClassTest)?;
        let call = self.b.ins().call(callee, &[bare, desc]);
        let found = self.b.inst_results(call)[0];
        self.b
            .ins()
            .jump(merge, &[codegen::ir::BlockArg::Value(found)]);
        self.b.switch_to_block(merge);
        Ok(result)
    }

    /// `==` over two `string`s or two `bytes`, as a `bool`.
    ///
    /// The same pointer is equal and two lengths that differ are not, so
    /// both answer without a call. Only two strings of one length call
    /// `nvs_runtime::nvs_str_eq`, which compares the bytes. Returns the result
    /// and the block that continues.
    fn emit_str_eq(&mut self, l: Value, r: Value) -> Result<(Value, Block), CodegenError> {
        let len_offset = i32::try_from(nvs_runtime::LEN_OFFSET)
            .map_err(|_| internal("a string-length offset past i32"))?;
        let lengths = self.b.create_block();
        let compare = self.b.create_block();
        let merge = self.b.create_block();
        let result = self.b.append_block_param(merge, types::I8);

        let same = self.b.ins().icmp(IntCC::Equal, l, r);
        let yes = self.b.ins().iconst(types::I8, 1);
        self.b.ins().brif(
            same,
            merge,
            &[codegen::ir::BlockArg::Value(yes)],
            lengths,
            &[],
        );

        self.b.switch_to_block(lengths);
        let l_len = self.b.ins().load(types::I64, trusted(), l, len_offset);
        let r_len = self.b.ins().load(types::I64, trusted(), r, len_offset);
        let differ = self.b.ins().icmp(IntCC::NotEqual, l_len, r_len);
        let no = self.b.ins().iconst(types::I8, 0);
        self.b.ins().brif(
            differ,
            merge,
            &[codegen::ir::BlockArg::Value(no)],
            compare,
            &[],
        );

        self.b.switch_to_block(compare);
        let callee = self.runtime_ref("nvs_str_eq", RuntimeSig::PtrEq)?;
        let call = self.b.ins().call(callee, &[l, r]);
        let equal = self.b.inst_results(call)[0];
        self.b
            .ins()
            .jump(merge, &[codegen::ir::BlockArg::Value(equal)]);

        self.b.switch_to_block(merge);
        Ok((result, merge))
    }

    /// `$obj->prop`: one load out of the receiver's field slot.
    ///
    /// The slot's *offset* comes from [`nvs_runtime::field_offset`], so this
    /// crate never restates the object layout — and the tag is not re-read,
    /// because the field's static type is already settled (see
    /// [`Self::load_value`]'s own note, which this shares).
    ///
    /// Nothing is retained here. `nvs_ir::ir::InstKind::FieldGet` reads the
    /// field without taking ownership, and `nvs_ir::lower::is_aliasing_read`
    /// makes the consumer insert the retain if it keeps the value.
    fn emit_field_get(
        &mut self,
        inst: &Inst,
        object: ValueId,
        class: &str,
        field: &str,
    ) -> Result<Value, CodegenError> {
        let offset = self.field_offset(class, field)?;
        let (base, _) = self.value(object)?;
        let ty = inst
            .ty
            .ok_or_else(|| internal("a property read with no representation"))?;
        self.emit_lend_check(inst, base, offset)?;
        self.load_value(base, offset, ty)
    }

    /// A debug build's check that a property read does not find the poison
    /// tag a lend wrote ([`nvs_runtime::Tag::LENT_POISON`]). On a match, a
    /// cold block calls [`nvs_runtime::nvs_lend_trap`] with the read's
    /// statement and returns its `FATAL`. A release build emits nothing.
    /// The read continues in a new block.
    fn emit_lend_check(
        &mut self,
        inst: &Inst,
        base: Value,
        offset: i32,
    ) -> Result<(), CodegenError> {
        if !cfg!(debug_assertions) {
            return Ok(());
        }
        let tag_offset =
            offset + i32::try_from(NvsValue::TAG_OFFSET).map_err(|_| internal("a tag past i32"))?;
        let tag = self.b.ins().load(types::I8, trusted(), base, tag_offset);
        let poisoned = self
            .b
            .ins()
            .icmp_imm_u(IntCC::Equal, tag, i64::from(Tag::LENT_POISON));
        let trap = self.b.create_block();
        let cont = self.b.create_block();
        self.b.ins().brif(poisoned, trap, &[], cont, &[]);
        self.b.set_cold_block(trap);
        self.b.switch_to_block(trap);
        let site = match &inst.raise_site {
            Some(source) => self.site_carrier(source, site_bytes(source))?,
            None => self.b.ins().iconst(types::I64, 0),
        };
        let callee = self.runtime_ref("nvs_lend_trap", RuntimeSig::StackCheck)?;
        let call = self.b.ins().call(callee, &[self.ctx_p, site]);
        let status = self.b.inst_results(call)[0];
        self.emit_return(status);
        self.b.switch_to_block(cont);
        Ok(())
    }

    /// A lent property's poison, or its own tag written back
    /// ([`nvs_ir::ir::InstKind::LendPoison`]). Only the tag byte is written,
    /// so the payload stays the slot's. A release build emits nothing.
    fn emit_lend_poison(
        &mut self,
        object: Option<ValueId>,
        class: &str,
        name: &str,
        ty: Ty,
        on: bool,
    ) -> Result<(), CodegenError> {
        if !cfg!(debug_assertions) {
            return Ok(());
        }
        let (base, offset) = match object {
            Some(object) => (self.value(object)?.0, self.field_offset(class, name)?),
            None => (self.statics_base(), self.static_offset(class, name)?),
        };
        let tag_offset =
            offset + i32::try_from(NvsValue::TAG_OFFSET).map_err(|_| internal("a tag past i32"))?;
        // A class value's tag depends on its word, so the restore reads the
        // payload the slot kept and writes the tag that word has.
        if !on && ty == Ty::ClassDesc {
            let bits_offset = offset
                + i32::try_from(NvsValue::BITS_OFFSET)
                    .map_err(|_| internal("a payload past i32"))?;
            let word = self.b.ins().load(types::I64, trusted(), base, bits_offset);
            let tag_word = self.class_tag_word(word);
            let value = self.b.ins().ireduce(types::I8, tag_word);
            self.b.ins().store(trusted(), value, base, tag_offset);
            return Ok(());
        }
        let byte = if on {
            Tag::LENT_POISON
        } else {
            tag_of(ty)? as u8
        };
        let value = self.b.ins().iconst(types::I8, i64::from(byte));
        self.b.ins().store(trusted(), value, base, tag_offset);
        Ok(())
    }

    /// Starts the hold that an [`InstKind::LendHold`] asked for, just before
    /// its call: the word at [`LENT_CALL_OFFSET`] becomes one. Gives the old
    /// word, which [`Self::end_lend_hold`] stores back, so a hold may be inside
    /// another. `None` where no hold waits.
    fn begin_lend_hold(&mut self) -> Result<Option<Value>, CodegenError> {
        if !std::mem::take(&mut self.lend_hold) {
            return Ok(None);
        }
        let offset = offset_i32(LENT_CALL_OFFSET)?;
        let old = self
            .b
            .ins()
            .load(types::I64, ctx_word(), self.ctx_p, offset);
        let one = self.b.ins().iconst(types::I64, 1);
        self.b.ins().store(ctx_word(), one, self.ctx_p, offset);
        Ok(Some(old))
    }

    /// Ends the hold [`Self::begin_lend_hold`] started, just after its call and
    /// before the status is tested, so every way out ends it.
    fn end_lend_hold(&mut self, old: Option<Value>) -> Result<(), CodegenError> {
        if let Some(old) = old {
            let offset = offset_i32(LENT_CALL_OFFSET)?;
            self.b.ins().store(ctx_word(), old, self.ctx_p, offset);
        }
        Ok(())
    }

    /// The start or the end of a hold on released generators
    /// ([`nvs_ir::ir::InstKind::ReleaseHold`]). The start is one store. The
    /// end is one load, one store and one branch, and a cold call where the
    /// hold kept a generator.
    fn emit_release_hold(&mut self, on: bool) -> Result<Block, CodegenError> {
        let offset = offset_i32(RELEASE_HOLD_OFFSET)?;
        if on {
            let one = self.b.ins().iconst(types::I64, 1);
            self.b.ins().store(ctx_word(), one, self.ctx_p, offset);
            return self.current_block();
        }
        let word = self
            .b
            .ins()
            .load(types::I64, ctx_word(), self.ctx_p, offset);
        let zero = self.b.ins().iconst(types::I64, 0);
        self.b.ins().store(ctx_word(), zero, self.ctx_p, offset);
        let kept = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, word, 1);
        let release = self.b.create_block();
        let cont = self.b.create_block();
        self.b.ins().brif(kept, release, &[], cont, &[]);
        self.b.set_cold_block(release);
        self.b.switch_to_block(release);
        let callee = self.runtime_ref("nvs_release_held", RuntimeSig::Refcount)?;
        self.b.ins().call(callee, &[self.ctx_p]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
        Ok(cont)
    }

    /// A generator's resume reads a parked local: one load out of the field
    /// slot, then a store of `null` into it, the value `New` left there.
    /// The loaded value keeps the slot's reference, so nothing is retained.
    fn emit_field_take(
        &mut self,
        inst: &Inst,
        object: ValueId,
        class: &str,
        field: &str,
    ) -> Result<Value, CodegenError> {
        let value = self.emit_field_get(inst, object, class, field)?;
        let offset = self.field_offset(class, field)?;
        let (base, _) = self.value(object)?;
        self.store_tag_and_bits(base, offset, Tag::Null, None)?;
        Ok(value)
    }

    /// Whether the slot of `class`'s field `field` holds a value: one load of
    /// its tag byte and one compare against `Tag::Unset`. The payload is not
    /// read, so the test is the same for every representation the field has.
    fn emit_field_is_init(
        &mut self,
        object: ValueId,
        class: &str,
        field: &str,
    ) -> Result<Value, CodegenError> {
        let offset = self.field_offset(class, field)?;
        let tag_offset =
            offset + i32::try_from(NvsValue::TAG_OFFSET).map_err(|_| internal("a tag past i32"))?;
        let (base, _) = self.value(object)?;
        let tag = self.b.ins().load(types::I8, trusted(), base, tag_offset);
        Ok(self
            .b
            .ins()
            .icmp_imm_u(IntCC::NotEqual, tag, i64::from(Tag::Unset as u8)))
    }

    /// `$issue->path`: one call to `nvs_runtime::nvs_object_slot_get`, which
    /// finds the slot by **name** on the receiver's own descriptor.
    ///
    /// Not the inline load [`Self::emit_field_get`] emits, and deliberately:
    /// an `rule:types/erased-member-access` shape value has no class label to resolve a layout
    /// under, and the receiver's static shape may be a *widened* view of a
    /// value that lays its slots out differently — see
    /// `nvs_ir::ir::InstKind::SlotGet`, which owns the whole decision. The
    /// field name goes in this unit's data section rather than through
    /// `nvs_str_new`, so the read costs a call and no allocation, and the IR's
    /// slot index rides along as the hint that keeps the runtime's lookup one
    /// comparison on the common case.
    ///
    /// The borrow is [`Self::emit_field_get`]'s unchanged: the runtime copies
    /// the slot's value into `out` without retaining, so the consumer inserts
    /// the retain if it keeps it.
    ///
    /// **`absent` picks the symbol and nothing else.** The guarded read's
    /// entry point takes the same arguments and answers the same status — it
    /// differs only in what a missing name does — so it is one other name
    /// over the one `RuntimeSig`, and no second emission. `nvs_ir::AbsentKey`
    /// owns which read gets which.
    fn emit_slot_get(
        &mut self,
        cur: Block,
        inst: &Inst,
        object: ValueId,
        field: &str,
        slot: u32,
        absent: AbsentKey,
    ) -> Result<Block, CodegenError> {
        let (name, len) = self.emit_bytes(field.as_bytes())?;
        let hint = self.b.ins().iconst(types::I64, i64::from(slot));
        let recv_p = self.materialize_receiver(object)?;

        let out_slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            VALUE_SIZE.cast_unsigned(),
            VALUE_ALIGN_SHIFT,
        ));
        let out_p = self.b.ins().stack_addr(types::I64, out_slot, 0);

        let symbol = match absent {
            AbsentKey::Throws => "nvs_object_slot_get",
            AbsentKey::Null => "nvs_object_slot_optional_get",
        };
        let callee = self.runtime_ref(symbol, RuntimeSig::SlotGet)?;
        let call = self
            .b
            .ins()
            .call(callee, &[self.ctx_p, recv_p, name, len, hint, out_p]);
        let status = self.b.inst_results(call)[0];
        let cont = self.emit_status_check(status, inst.on_error)?;

        let ty = inst
            .ty
            .ok_or_else(|| internal("a shape-field read with no representation"))?;
        let value = self.load_value(out_p, 0, ty)?;
        self.define(inst, value)?;
        let _ = cur;
        Ok(cont)
    }

    /// `$x is { path: string }`'s per-field presence question: one call to
    /// `nvs_runtime::nvs_object_slot_probe`, on [`Self::emit_slot_get`]'s
    /// arguments less the two the read needs and this does not.
    ///
    /// **No status check and no landing block**, because the helper cannot
    /// fail — see `nvs_ir::ir::InstKind::SlotProbe`, which owns why the
    /// question is total. That is also why the current block is not returned:
    /// nothing here splits it, so this emits like
    /// [`Self::emit_class_test`] rather than like the read.
    ///
    /// The name goes in this unit's data section and the slot index rides
    /// along as the hint, both for [`Self::emit_slot_get`]'s reasons.
    fn emit_slot_probe(
        &mut self,
        object: ValueId,
        field: &str,
        slot: u32,
    ) -> Result<Value, CodegenError> {
        let (name, len) = self.emit_bytes(field.as_bytes())?;
        let hint = self.b.ins().iconst(types::I64, i64::from(slot));
        let recv_p = self.materialize_receiver(object)?;
        let callee = self.runtime_ref("nvs_object_slot_probe", RuntimeSig::SlotProbe)?;
        let call = self.b.ins().call(callee, &[recv_p, name, len, hint]);
        Ok(self.b.inst_results(call)[0])
    }

    /// `$issue->path = "x";`: one call to `nvs_runtime::nvs_object_slot_set`,
    /// [`Self::emit_slot_get`]'s write half and a call for the same reason —
    /// a shape value has no class label to resolve a layout under, and the
    /// receiver's static shape may be a widened view of a value that lays its
    /// slots out differently.
    ///
    /// The value is materialized into a caller-owned 16-byte stack slot and
    /// passed by address, exactly as the read's result travels back: the
    /// runtime has to see the *tag*, both to check it against what the
    /// concrete class declares the field to hold and to release what the slot
    /// held, and neither is a fact the static representation here carries. A
    /// second slot takes the helper ABI's ignored result.
    ///
    /// Defines nothing, and inserts no retain or release: the runtime retains
    /// what it stores and releases what it displaced — see
    /// `nvs_ir::ir::InstKind::SlotSet`, which owns why this one field write
    /// borrows where [`Self::emit_field_set`] transfers.
    fn emit_slot_set(
        &mut self,
        inst: &Inst,
        object: ValueId,
        field: &str,
        slot: u32,
        value: ValueId,
        erased: bool,
    ) -> Result<Block, CodegenError> {
        let (name, len) = self.emit_bytes(field.as_bytes())?;
        let hint = self.b.ins().iconst(types::I64, i64::from(slot));
        let erased = self.b.ins().iconst(types::I8, i64::from(erased));
        let recv_p = self.materialize_receiver(object)?;
        let (value, value_ty) = self.value(value)?;

        let in_slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            VALUE_SIZE.cast_unsigned(),
            VALUE_ALIGN_SHIFT,
        ));
        let in_p = self.b.ins().stack_addr(types::I64, in_slot, 0);
        self.store_value(in_p, 0, value, value_ty)?;

        let out_slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            VALUE_SIZE.cast_unsigned(),
            VALUE_ALIGN_SHIFT,
        ));
        let out_p = self.b.ins().stack_addr(types::I64, out_slot, 0);

        let callee = self.runtime_ref("nvs_object_slot_set", RuntimeSig::SlotSet)?;
        let call = self.b.ins().call(
            callee,
            &[self.ctx_p, recv_p, name, len, hint, erased, in_p, out_p],
        );
        let status = self.b.inst_results(call)[0];
        self.emit_status_check(status, inst.on_error)
    }

    /// `$obj->$key`: one call to `nvs_runtime::nvs_object_key_get`, which is
    /// [`Self::emit_slot_get`]'s runtime helper with the name read out of a
    /// value instead of out of this unit's data section.
    ///
    /// The key travels the way the receiver does — a caller-owned 16-byte
    /// [`nvs_runtime::Value`] passed by address — rather than as the `(ptr,
    /// len)` pair a constant name is. That costs two stores and buys the whole
    /// difference: compiled code here holds a `Ty::Str` in whatever
    /// representation the site's own type gave it, and the string's bytes are
    /// behind a header only the runtime knows the layout of.
    ///
    /// There is no slot hint: `nvs_ir::ir::InstKind::KeyGet` has no static name
    /// to have taken a position from, which is exactly what makes it a keyed
    /// access. The borrow is [`Self::emit_slot_get`]'s unchanged.
    fn emit_key_get(
        &mut self,
        inst: &Inst,
        object: ValueId,
        key: ValueId,
    ) -> Result<Block, CodegenError> {
        let recv_p = self.materialize_receiver(object)?;
        let key_p = self.materialize_receiver(key)?;

        let out_slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            VALUE_SIZE.cast_unsigned(),
            VALUE_ALIGN_SHIFT,
        ));
        let out_p = self.b.ins().stack_addr(types::I64, out_slot, 0);

        let callee = self.runtime_ref("nvs_object_key_get", RuntimeSig::KeyGet)?;
        let call = self
            .b
            .ins()
            .call(callee, &[self.ctx_p, recv_p, key_p, out_p]);
        let status = self.b.inst_results(call)[0];
        let cont = self.emit_status_check(status, inst.on_error)?;

        let ty = inst
            .ty
            .ok_or_else(|| internal("a keyed property read with no representation"))?;
        let value = self.load_value(out_p, 0, ty)?;
        self.define(inst, value)?;
        Ok(cont)
    }

    /// `$obj->$key = v;`: one call to `nvs_runtime::nvs_object_key_set`,
    /// [`Self::emit_key_get`]'s write half and [`Self::emit_slot_set`] with the
    /// same one substitution. The receiver, the key and the stored value all
    /// travel by address here, each for the reason those functions already
    /// state.
    fn emit_key_set(
        &mut self,
        inst: &Inst,
        object: ValueId,
        key: ValueId,
        value: ValueId,
    ) -> Result<Block, CodegenError> {
        let recv_p = self.materialize_receiver(object)?;
        let key_p = self.materialize_receiver(key)?;
        let in_p = self.materialize_receiver(value)?;

        let out_slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            VALUE_SIZE.cast_unsigned(),
            VALUE_ALIGN_SHIFT,
        ));
        let out_p = self.b.ins().stack_addr(types::I64, out_slot, 0);

        let callee = self.runtime_ref("nvs_object_key_set", RuntimeSig::KeySet)?;
        let call = self
            .b
            .ins()
            .call(callee, &[self.ctx_p, recv_p, key_p, in_p, out_p]);
        let status = self.b.inst_results(call)[0];
        self.emit_status_check(status, inst.on_error)
    }

    /// The receiver of an `rule:types/erased-member-access` name-keyed access, in the one shape
    /// both halves of it take: a caller-owned 16-byte
    /// [`nvs_runtime::Value`] passed by address.
    ///
    /// Not the bare pointer a [`Self::emit_field_get`] receiver is, and the
    /// difference is the whole erased half of that rule: this access may reach a
    /// `mixed`, whose tag no pass before it proved (`ReceiverProof::Erased`
    /// in `nvs_ir::lower::expr`). The runtime therefore has to *see* the tag —
    /// checking it where it already checks the name — so a `mixed` holding an
    /// `int` throws instead of being dereferenced as a pointer.
    ///
    /// A receiver that is statically a [`Ty::Object`] pays two stores for
    /// that uniformity, on a path that was already one call.
    fn materialize_receiver(&mut self, object: ValueId) -> Result<Value, CodegenError> {
        let (base, base_ty) = self.value(object)?;
        let slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            VALUE_SIZE.cast_unsigned(),
            VALUE_ALIGN_SHIFT,
        ));
        let recv_p = self.b.ins().stack_addr(types::I64, slot, 0);
        self.store_value(recv_p, 0, base, base_ty)?;
        Ok(recv_p)
    }

    /// `$obj->prop = expr;`: one store into the receiver's field slot.
    ///
    /// A plain store, with no release of what the slot held:
    /// `nvs_ir::lower::lower_reassignment` reads the previous value with a
    /// `FieldGet` ahead of this instruction and releases it after. That split
    /// is why this is not `nvs_runtime::nvs_object_field_set`, which releases
    /// for its caller.
    fn emit_field_set(
        &mut self,
        object: ValueId,
        class: &str,
        field: &str,
        value: ValueId,
    ) -> Result<(), CodegenError> {
        let offset = self.field_offset(class, field)?;
        let (base, _) = self.value(object)?;
        let (value, ty) = self.value(value)?;
        self.store_value(base, offset, value, ty)
    }

    /// `Class::$prop`: two loads — the request's static-slot base out of the
    /// context, then the payload out of the slot.
    ///
    /// The same shape [`Self::emit_field_get`] has once its receiver is in
    /// hand, and for the same reason: the slot's static type is settled, so
    /// the tag is not re-read. What replaces the receiver is one load at
    /// [`nvs_runtime::STATICS_OFFSET`] — a hot-word read exactly like the
    /// safepoint poll's, against a pointer `nvs_runtime::Ctx::install_statics`
    /// armed before any of this unit's code ran.
    ///
    /// Nothing is retained: the slot keeps its one reference and
    /// `nvs_ir::ir::InstKind::StaticGet` borrows, so the consumer inserts the
    /// retain if it keeps the value.
    fn emit_static_get(
        &mut self,
        inst: &Inst,
        class: &str,
        name: &str,
    ) -> Result<Value, CodegenError> {
        let offset = self.static_offset(class, name)?;
        let base = self.statics_base();
        let ty = inst
            .ty
            .ok_or_else(|| internal("a static property read with no representation"))?;
        self.emit_lend_check(inst, base, offset)?;
        self.load_value(base, offset, ty)
    }

    /// `Class::$prop = v`: [`Self::emit_static_get`]'s store side, and
    /// [`Self::emit_field_set`]'s policy unchanged — the release of what the
    /// slot held is the IR's, emitted after this.
    fn emit_static_set(
        &mut self,
        class: &str,
        name: &str,
        value: ValueId,
    ) -> Result<(), CodegenError> {
        let offset = self.static_offset(class, name)?;
        let base = self.statics_base();
        let (value, ty) = self.value(value)?;
        self.store_value(base, offset, value, ty)
    }

    /// This request's static-slot base, loaded out of the context.
    ///
    /// Re-loaded per access rather than hoisted to function entry: nothing in
    /// a frame can re-arm the vector — `install_statics` runs before the
    /// request's first frame — so the two are equivalent, and leaving the load
    /// where the access is keeps it out of the far more common function that
    /// touches no static at all.
    fn statics_base(&mut self) -> Value {
        let offset = i32::try_from(nvs_runtime::STATICS_OFFSET)
            .unwrap_or_else(|_| unreachable!("the statics base sits within the context's head"));
        self.b
            .ins()
            .load(types::I64, ctx_word(), self.ctx_p, offset)
    }

    /// The byte offset of `class::$name`'s slot within this request's static
    /// storage, as an `i32` Cranelift memory operand.
    fn static_offset(&self, class: &str, name: &str) -> Result<i32, CodegenError> {
        let slot = self.classes.static_slot(class, name).ok_or_else(|| {
            CodegenError::Unsupported(format!(
                "the static property `{class}::${name}`, which this unit declares no slot for"
            ))
        })?;
        i32::try_from(usize::try_from(slot).unwrap_or(usize::MAX) * size_of::<NvsValue>())
            .map_err(|_| internal("a static property sitting past a 2 GiB offset"))
    }

    /// The byte offset of `class::field` within an instance, as an `i32`
    /// Cranelift memory operand.
    fn field_offset(&self, class: &str, field: &str) -> Result<i32, CodegenError> {
        let slot = self.classes.slot(class, field).ok_or_else(|| {
            CodegenError::Unsupported(format!(
                "the property `{class}::{field}`, which this unit declares no slot for"
            ))
        })?;
        i32::try_from(nvs_runtime::field_offset(slot))
            .map_err(|_| internal("a property sitting past a 2 GiB offset"))
    }

    /// `rule:testing/debug-probes`'s call-site probe, emitted twice per call: once before and once
    /// after, `status` distinguishing them.
    ///
    /// Exactly [`Self::emit_stmt_probe`]'s shape — one load of the debug-flags
    /// word, one predicted-not-taken branch, an out-of-line call that never
    /// runs while every bit is off — because it is the same mechanism at a
    /// different site, and `rule:testing/debug-probes`'s whole argument is that both are one
    /// cost class rather than a second compiled tier.
    ///
    /// The word is re-read at the exit site rather than the entry site's load
    /// being reused: a request may turn tracing on or off *during* the call,
    /// and `nvs_probe_call_exit`'s own doc comment says why recording that
    /// honestly beats a balanced-looking reconstruction.
    fn emit_call_probe(
        &mut self,
        symbol: &'static str,
        sig: RuntimeSig,
        label: (Value, Value),
        status: Option<Value>,
    ) -> Result<(), CodegenError> {
        let (slow, cont) = self.emit_probe_branch()?;
        self.b.switch_to_block(slow);
        let probe = self.runtime_ref(symbol, sig)?;
        let (address, len) = label;
        match status {
            None => {
                self.b.ins().call(probe, &[self.ctx_p, address, len]);
            }
            Some(status) => {
                self.b
                    .ins()
                    .call(probe, &[self.ctx_p, address, len, status]);
            }
        }
        self.b.ins().jump(cont, &[]);

        self.b.switch_to_block(cont);
        Ok(())
    }

    /// A [`codegen::ir::FuncRef`] for one of the unit's own functions, cached
    /// per emitted function the same way [`Self::runtime_ref`] caches an
    /// import.
    ///
    /// **The reference is deliberately not colocated.** `cranelift-module`
    /// derives `colocated` from `linkage.is_final()`, which is true for a
    /// function this unit defines, and a colocated callee lowers to a 32-bit
    /// PC-relative `call rel32` — correct only while caller and callee sit
    /// within ±2 GiB of one another. Nothing guarantees that: `cranelift-jit`
    /// asks the OS for each code allocation separately, and when two of them
    /// land further apart than that it panics *inside cranelift* applying the
    /// relocation — `TryFromIntError(PosOverflow)` out of an `i32::try_from`
    /// in its `compiled_blob.rs`, where no diagnostic of ours can reach.
    /// Clearing the flag emits `movabs rax, imm64; call rax`, which has no
    /// range at all, and is the same absolute form
    /// `use_colocated_libcalls = false` already gives every runtime helper
    /// call [`Self::runtime_ref`] returns.
    ///
    /// **It costs one instruction per call and nothing else.** Measured with
    /// callgrind (`rule:testing/perf-two-mechanisms`'s currency): a naive
    /// recursive `fib`, the most call-bound program and so the worst one,
    /// gains almost exactly one retired instruction per call it makes.
    /// Programs that are not call-bound stay inside the noise floor — JSON
    /// encoding, array map and filter, and method dispatch alike, that last
    /// because an instance method already dispatches
    /// through `call_indirect` and never took this path. `rule:programs/memory-priority`'s ordering
    /// spends latency to rule out a crash, which is the direction it allows and
    /// not the reverse.
    fn callee_ref(&mut self, target: &str) -> Result<codegen::ir::FuncRef, CodegenError> {
        if let Some(reference) = self.callee_refs.get(target) {
            return Ok(*reference);
        }
        let id = self
            .classes
            .function(target)
            .ok_or_else(|| CodegenError::UnknownTarget {
                caller: self.f.name.to_string(),
                target: target.to_owned(),
            })?;
        let reference = self.module.declare_func_in_func(id, self.b.func);
        self.b.func.dfg.ext_funcs[reference].colocated = false;
        self.callee_refs.insert(target.to_owned(), reference);
        Ok(reference)
    }

    /// `.` concatenation: one call, which allocates the joined buffer once
    /// however many pieces there are — or not at all, where it can write into
    /// the leading piece's own.
    ///
    /// **Which call is the piece count.** Two pieces stay on the two-argument
    /// `nvs_str_concat`, which is the common shape and reads both operands out
    /// of registers. Three or more go to `nvs_str_concat_n` through a
    /// [`Self::pointer_array_slot`] — the same stack-array shape a helper
    /// call's argument list already uses, over bare `StrHeader` pointers
    /// instead of 16-byte `Value`s. Both allocate at most one buffer, which is
    /// the whole point of `nvs_ir::ir::InstKind::Concat` being n-ary.
    ///
    /// No status check and no `Value` materialization: like `nvs_str_new`,
    /// these are memory primitives over bare `StrHeader` pointers rather than
    /// `rule:errors/propagation` helpers, because they cannot fail — see `nvs-runtime`'s
    /// "primitives compiled code calls" section for that split. Both calls
    /// consume the reference the leading piece arrives with and produce the one
    /// the result carries, exactly as [`Self::emit_str_append`]'s does, so
    /// nothing is retained or released around either here;
    /// `nvs_ir::ir::InstKind::Concat`'s own doc comment owns that protocol and
    /// `nvs-ir` emits the retains and releases the rest of the pieces need.
    fn emit_concat(&mut self, pieces: &[ConcatPart]) -> Result<Value, CodegenError> {
        if let [first, rest @ ..] = pieces
            && first.kind == PartKind::Str
            && !ConcatPart::all_str(rest)
        {
            // A string followed by typed parts is an append onto that string,
            // which consumes it as the protocol above says: written in place
            // when nothing else holds it, and copied once when something does.
            return self.emit_str_append(first.value, rest);
        }
        if !ConcatPart::all_str(pieces) {
            return self.emit_concat_parts(pieces);
        }
        let mut operands = Vec::with_capacity(pieces.len());
        for piece in pieces {
            let (value, ty) = self.value(piece.value)?;
            if !matches!(ty, Ty::Str | Ty::Bytes) {
                return Err(internal(
                    "a concatenation operand that lowering left unconverted",
                ));
            }
            operands.push(value);
        }
        // Two operands is the common shape and keeps the two-argument call:
        // nothing is stored, nothing is addressed, and `nvs_str_concat` reads
        // its pieces straight out of registers.
        if let [l, r] = operands[..] {
            let callee = self.runtime_ref("nvs_str_concat", RuntimeSig::StrConcat)?;
            let call = self.b.ins().call(callee, &[l, r]);
            return Ok(self.b.inst_results(call)[0]);
        }
        if operands.len() < 2 {
            return Err(internal("a concatenation of fewer than two operands"));
        }
        let count = i32::try_from(operands.len())
            .map_err(|_| internal("a concatenation past i32 pieces"))?;
        let base = self.pointer_array_slot(count);
        for (index, operand) in operands.iter().enumerate() {
            let offset = i32::try_from(index)
                .map_err(|_| internal("a concatenation past i32 pieces"))?
                * POINTER_SIZE;
            self.b.ins().store(trusted(), *operand, base, offset);
        }
        let len = self.b.ins().iconst(types::I64, i64::from(count));
        let callee = self.runtime_ref("nvs_str_concat_n", RuntimeSig::StrConcat)?;
        let call = self.b.ins().call(callee, &[base, len]);
        Ok(self.b.inst_results(call)[0])
    }

    /// A join with a piece that is not a string: one call to
    /// `nvs_str_concat_parts` over a stack array of `nvs_runtime::StrPart`s.
    ///
    /// Each part is two words, its kind and then its payload: a `StrHeader`
    /// pointer for a string kind, an `i64` for an integer and a placeholder.
    /// A placeholder's kind word is the one `nvs-ir` carries, stored as it
    /// is. The runtime measures
    /// every part, allocates the result once, and writes the digits and the
    /// escaped text straight into it. It reads every part and consumes none,
    /// so nothing is retained or released here, and `nvs-ir` releases each
    /// fresh piece after this call. It cannot fail, so it has no status check,
    /// like [`Self::emit_concat`]'s two calls.
    fn emit_concat_parts(&mut self, pieces: &[ConcatPart]) -> Result<Value, CodegenError> {
        let (base, len) = self.parts_array(pieces)?;
        let callee = self.runtime_ref("nvs_str_concat_parts", RuntimeSig::StrConcat)?;
        let call = self.b.ins().call(callee, &[base, len]);
        Ok(self.b.inst_results(call)[0])
    }

    /// A stack array of `nvs_runtime::StrPart`s for `pieces`, and its count,
    /// as `nvs_str_concat_parts` and `nvs_str_append_parts` read it.
    fn parts_array(&mut self, pieces: &[ConcatPart]) -> Result<(Value, Value), CodegenError> {
        let count = i32::try_from(pieces.len()).map_err(|_| internal("a join past i32 pieces"))?;
        if count == 0 {
            return Err(internal("a join of no pieces"));
        }
        let words = count
            .checked_mul(2)
            .ok_or_else(|| internal("a join past i32 pieces"))?;
        let base = self.pointer_array_slot(words);
        for (index, piece) in pieces.iter().enumerate() {
            let (value, ty) = self.value(piece.value)?;
            let kind = match (piece.kind, ty) {
                (PartKind::Str, Ty::Str | Ty::Bytes) => StrPart::STR,
                (PartKind::Int, Ty::Int) => StrPart::INT,
                (PartKind::Uint, Ty::Uint) => StrPart::UINT,
                (PartKind::HtmlText, Ty::Str) => StrPart::HTML_TEXT,
                (PartKind::Format(word), Ty::Int | Ty::Uint) => word,
                _ => {
                    return Err(internal(
                        "a join piece whose kind does not match its representation",
                    ));
                }
            };
            let offset = i32::try_from(index)
                .ok()
                .and_then(|index| index.checked_mul(2 * POINTER_SIZE))
                .ok_or_else(|| internal("a join past i32 pieces"))?;
            let kind = self.b.ins().iconst(types::I64, kind.cast_signed());
            self.b.ins().store(trusted(), kind, base, offset);
            self.b
                .ins()
                .store(trusted(), value, base, offset + POINTER_SIZE);
        }
        let len = self.b.ins().iconst(types::I64, i64::from(count));
        Ok((base, len))
    }

    /// `.=` on a `string` local, a plain property or a static property: one
    /// call, which writes into the target's own buffer whenever it is solely
    /// owned and has the room, and separates copy-on-write when it is not.
    ///
    /// One [`PartKind::Str`] part calls `nvs_str_append`, the same
    /// two-pointers-to-a-pointer shape [`Self::emit_concat`] calls, so it
    /// shares [`RuntimeSig::StrConcat`]. Any other list calls
    /// `nvs_str_append_parts` over [`Self::parts_array`]'s stack array. Both
    /// consume the reference `target` arrived with and produce the one the
    /// result carries, which is `nvs_ir::ir::InstKind::StrAppend`'s protocol
    /// and why nothing is retained or released around either here. Neither
    /// can fail, so neither has a status check.
    fn emit_str_append(
        &mut self,
        target: ValueId,
        suffix: &[ConcatPart],
    ) -> Result<Value, CodegenError> {
        let (t, tty) = self.value(target)?;
        if !matches!(tty, Ty::Str | Ty::Bytes) {
            return Err(internal(
                "a string-append target that lowering left unconverted",
            ));
        }
        if let [only] = suffix
            && only.kind == PartKind::Str
        {
            let (s, sty) = self.value(only.value)?;
            if !matches!(sty, Ty::Str | Ty::Bytes) {
                return Err(internal(
                    "a string-append operand that lowering left unconverted",
                ));
            }
            let callee = self.runtime_ref("nvs_str_append", RuntimeSig::StrConcat)?;
            let call = self.b.ins().call(callee, &[t, s]);
            return Ok(self.b.inst_results(call)[0]);
        }
        let (base, len) = self.parts_array(suffix)?;
        let callee = self.runtime_ref("nvs_str_append_parts", RuntimeSig::StrAppendParts)?;
        let call = self.b.ins().call(callee, &[t, base, len]);
        Ok(self.b.inst_results(call)[0])
    }

    /// A 16-byte stack slot and its address — the one shape a [`NvsValue`]
    /// crosses a runtime-primitive boundary in, since a struct that size is
    /// classified differently by the SysV and Windows x64 ABIs (see
    /// `nvs_runtime::array`'s own note).
    fn value_slot(&mut self) -> Value {
        let slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            VALUE_SIZE.cast_unsigned(),
            VALUE_ALIGN_SHIFT,
        ));
        self.b.ins().stack_addr(types::I64, slot, 0)
    }

    /// A stack slot holding `count` consecutive raw pointers, and its address
    /// — [`Self::value_slot`] for a runtime primitive that takes a *list* of
    /// bare pointers rather than one [`nvs_runtime::Value`].
    ///
    /// Frame-scoped, like every Cranelift stack slot: an n-ary concatenation
    /// inside a loop allocates this once per call site and restages into it
    /// every iteration, so what it costs is `count` stores and nothing else.
    fn pointer_array_slot(&mut self, count: i32) -> Value {
        let slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            (count * POINTER_SIZE).cast_unsigned(),
            POINTER_ALIGN_SHIFT,
        ));
        self.b.ins().stack_addr(types::I64, slot, 0)
    }

    /// `[...]`: one allocation, then one write per entry.
    ///
    /// `nvs_ir::ir::InstKind::ArrayNew` carries each key as a decimal string
    /// computed at lowering time, so each one is emitted here exactly like a
    /// `ConstStr` — an immortal header in the data section whose reference
    /// transfers straight into the array, which is why no retain accompanies
    /// it. The transfer is what it always was: the array owns a reference and
    /// releases it when it is freed, and that release happens to be the no-op
    /// [`nvs_runtime::IMMORTAL_REFCOUNT`] describes. Each write yields the
    /// array the next one writes into, per that instruction's
    /// consume-one-reference-yield-one protocol, and threading it is
    /// load-bearing rather than tidy: `nvs_runtime::nvs_array_new` hands back
    /// the thread's empty singleton, whose count is never 1, so the **first**
    /// write here always separates and hands back a different pointer. Only
    /// the writes after it are solely owned.
    ///
    /// One reading follows from that and is worth having when a leak report is
    /// in front of you: every non-empty array literal's header is allocated
    /// inside `NvsArray::make_unique`, under this chain's first
    /// `nvs_array_set`. A valgrind stack naming that frame names an ordinary
    /// literal, and says nothing about the write path it was allocated on.
    fn emit_array_new(&mut self, entries: &[(String, ValueId)]) -> Result<Value, CodegenError> {
        let callee = self.runtime_ref("nvs_array_new", RuntimeSig::ArrayNew)?;
        let call = self.b.ins().call(callee, &[]);
        let mut array = self.b.inst_results(call)[0];

        for (key, value) in entries {
            let key = self.emit_immortal_str(key.as_bytes())?;

            let slot = self.value_slot();
            let (value, ty) = self.value(*value)?;
            self.store_value(slot, 0, value, ty)?;

            let set = self.runtime_ref("nvs_array_set", RuntimeSig::ArraySet)?;
            let call = self.b.ins().call(set, &[array, key, slot]);
            array = self.b.inst_results(call)[0];
        }
        Ok(array)
    }

    /// One of the program's constant arrays: `nvs_array_constant(ctx, slot)`, which
    /// returns the core's array with one more reference. It cannot fail, so it
    /// takes the two-argument shape `nvs_str_eq` has and no status check.
    fn emit_const_array(
        &mut self,
        recipe: &nvs_runtime::FieldDefault,
    ) -> Result<Value, CodegenError> {
        let slot = self.classes.constant_slot(recipe).ok_or_else(|| {
            internal("a constant array whose recipe the unit's slot table does not hold")
        })?;
        let callee = self.runtime_ref("nvs_array_constant", RuntimeSig::ArrayConstant)?;
        let slot = self.b.ins().iconst(types::I64, i64::from(slot));
        let call = self.b.ins().call(callee, &[self.ctx_p, slot]);
        Ok(self.b.inst_results(call)[0])
    }

    /// `$a[$k] = expr;` and `$a[] = expr;`: one call that consumes the array
    /// and yields the array that now holds the entry.
    ///
    /// `symbol` and `sig` come from the caller because an `ArraySet` picks
    /// between `nvs_array_set` and `nvs_array_set_index` off its key
    /// operand's representation, while an `ArrayAppend` has no key to pick
    /// with. The *read* side picks nothing here at all: an
    /// `nvs_ir::ir::InstKind::ArrayGet` can throw, so it goes through
    /// [`Self::emit_helper`] against one entry point that tells the two key
    /// representations apart by tag.
    ///
    /// No refcount operation of any kind. `nvs_ir::ir::InstKind::ArraySet`'s
    /// own doc comment owns that rule: the reference the primitive consumes
    /// and the one it yields are the holder's same one slot, and `nvs-ir`
    /// already emitted whatever retain the key and value needed.
    fn emit_array_write(
        &mut self,
        symbol: &'static str,
        sig: RuntimeSig,
        array: ValueId,
        key: Option<ValueId>,
        value: ValueId,
    ) -> Result<Value, CodegenError> {
        let (array, _) = self.value(array)?;
        let key = key.map(|k| self.value(k)).transpose()?.map(|(v, _)| v);
        let slot = self.value_slot();
        let (value, ty) = self.value(value)?;
        self.store_value(slot, 0, value, ty)?;

        let callee = self.runtime_ref(symbol, sig)?;
        let call = match key {
            Some(key) => self.b.ins().call(callee, &[array, key, slot]),
            None => self.b.ins().call(callee, &[array, slot]),
        };
        Ok(self.b.inst_results(call)[0])
    }

    /// `$a[$k] = expr;` with a [`Ty::Tagged`] key: `nvs_ir`'s `uint`
    /// subscript, an `int` where its value fits one and a rendered string
    /// where it does not. One compare of the tag byte picks
    /// `nvs_array_set_index` or `nvs_array_set`, and the two calls join at a
    /// block that takes the array either one yields, which is the block it
    /// returns beside that array.
    ///
    /// The ownership is [`Self::emit_array_write`]'s: an `int` payload owns
    /// nothing, and the string payload's one reference is the one
    /// `nvs_array_set` consumes.
    fn emit_tagged_key_array_set(
        &mut self,
        array: ValueId,
        key: ValueId,
        value: ValueId,
    ) -> Result<(Value, Block), CodegenError> {
        let (array, _) = self.value(array)?;
        let (key, _) = self.value(key)?;
        let (tag_word, bits) = self.split_tagged(key);
        let slot = self.value_slot();
        let (value, ty) = self.value(value)?;
        self.store_value(slot, 0, value, ty)?;

        let tag = self.b.ins().band_imm_u(tag_word, 0xff);
        let is_int = self
            .b
            .ins()
            .icmp_imm_u(IntCC::Equal, tag, i64::from(Tag::Int as u8));
        let index = self.b.create_block();
        let keyed = self.b.create_block();
        let done = self.b.create_block();
        let written = self.b.append_block_param(done, types::I64);
        self.b.ins().brif(is_int, index, &[], keyed, &[]);

        self.b.switch_to_block(index);
        let callee = self.runtime_ref("nvs_array_set_index", RuntimeSig::ArraySetIndex)?;
        let call = self.b.ins().call(callee, &[array, bits, slot]);
        let result = self.b.inst_results(call)[0];
        self.b
            .ins()
            .jump(done, &[codegen::ir::BlockArg::Value(result)]);

        self.b.switch_to_block(keyed);
        let callee = self.runtime_ref("nvs_array_set", RuntimeSig::ArraySet)?;
        let call = self.b.ins().call(callee, &[array, bits, slot]);
        let result = self.b.inst_results(call)[0];
        self.b
            .ins()
            .jump(done, &[codegen::ir::BlockArg::Value(result)]);

        self.b.switch_to_block(done);
        Ok((written, done))
    }

    /// `$a[] = expr;`: an array write that can fail, so one emitted as a
    /// status check rather than as a value.
    ///
    /// PHP 8.5 refuses an append whose next integer key is already live, and
    /// `nvs_runtime::nvs_array_append` matches that refusal — see its own doc
    /// comment, and `nvs_runtime::array`'s *the append is the one array write
    /// with a fault channel*, which owns the signature. The array it yields
    /// comes back through a caller-owned pointer-wide slot, and on the error
    /// edge there is nothing to re-point: the refusal leaves the pointer the
    /// frame already holds live and owned.
    fn emit_array_append(
        &mut self,
        inst: &Inst,
        array: ValueId,
        value: ValueId,
    ) -> Result<Block, CodegenError> {
        let (array, _) = self.value(array)?;
        let in_p = self.value_slot();
        let (value, ty) = self.value(value)?;
        self.store_value(in_p, 0, value, ty)?;

        let out_slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            u32::try_from(std::mem::size_of::<usize>()).unwrap_or(8),
            3,
        ));
        let out_p = self.b.ins().stack_addr(types::I64, out_slot, 0);

        let callee = self.runtime_ref("nvs_array_append", RuntimeSig::ArrayAppend)?;
        let call = self.b.ins().call(callee, &[self.ctx_p, array, in_p, out_p]);
        let status = self.b.inst_results(call)[0];
        let cont = self.emit_status_check(status, inst.on_error)?;

        let written = self.b.ins().load(types::I64, trusted(), out_p, 0);
        self.define(inst, written)?;
        Ok(cont)
    }

    /// `[...$a]`: the whole-array copy, and the other write emitted as a
    /// status check. An owned spread calls `nvs_array_spread_owned`, which
    /// has the same signature and the same error edge.
    ///
    /// [`Self::emit_array_append`] with an array pointer where that one builds
    /// a 16-byte value slot — the subject is borrowed, so nothing about it is
    /// stored or read back. The error edge does not load `out_p`: on a failure
    /// the runtime frees any copy it made and leaves this frame its reference
    /// to `array`, which the landing block releases. `nvs_runtime`'s
    /// `a_spread_the_memory_limit_stops_leaves_the_caller_its_reference` holds
    /// that for the shared empty array. Which entry is renumbered and which keeps
    /// its key is `nvs_runtime::nvs_array_spread`'s, not this crate's: the
    /// whole point of one instruction here is that no key crosses this
    /// boundary at all.
    fn emit_array_spread(
        &mut self,
        inst: &Inst,
        array: ValueId,
        subject: ValueId,
        owned: bool,
    ) -> Result<Block, CodegenError> {
        let (array, _) = self.value(array)?;
        let (subject, _) = self.value(subject)?;
        let symbol = if owned {
            "nvs_array_spread_owned"
        } else {
            "nvs_array_spread"
        };

        let out_slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            u32::try_from(std::mem::size_of::<usize>()).unwrap_or(8),
            3,
        ));
        let out_p = self.b.ins().stack_addr(types::I64, out_slot, 0);

        let callee = self.runtime_ref(symbol, RuntimeSig::ArraySpread)?;
        let call = self
            .b
            .ins()
            .call(callee, &[self.ctx_p, array, subject, out_p]);
        let status = self.b.inst_results(call)[0];
        let cont = self.emit_status_check(status, inst.on_error)?;

        let written = self.b.ins().load(types::I64, trusted(), out_p, 0);
        self.define(inst, written)?;
        Ok(cont)
    }

    /// A retain or release of one refcounted value.
    ///
    /// A retain of a string, a `bytes`, an object or an array is inline, and
    /// repeats the runtime entry's own work: a null test, a load of the count,
    /// a compare against `IMMORTAL_REFCOUNT` (not for an array, which has no
    /// such count) and a store of the count plus one. It never calls. A release
    /// outside a landing block is inline too: a null test, a load and one
    /// unsigned compare, and a store of the count minus one when that leaves it
    /// above zero. A count of one or an immortal count calls the entry, in a
    /// cold block, and the entry is the only place a value is freed. An
    /// object's bound is its revoked flag rather than the immortal count, so a
    /// revoked object's release calls the entry, which masks the flag. A release
    /// in a landing block stays a call; the crate docs' § *The inline retain*
    /// give the figures. The `const` block beside [`IMMORTAL_REFCOUNT_I64`]
    /// asserts the layout both rely on.
    ///
    /// An object's or an array's release is where a whole graph can be freed
    /// at once. `nvs_runtime::release`'s own docs explain why that sweep is
    /// one iterative worklist shared by both, which is what keeps it a single
    /// call.
    fn emit_refcount(&mut self, retain: bool, value: Value, ty: Ty) -> Result<(), CodegenError> {
        // A tagged value's payload may or may not be refcounted, and its own
        // tag is what says which — so the branch is the runtime's, out of
        // line, rather than this table's. `nvs_ir::Ty::Tagged` states what
        // that costs.
        if ty == Ty::Tagged {
            let symbol = if retain {
                "nvs_value_retain"
            } else {
                "nvs_value_release"
            };
            let (tag_word, bits) = self.split_tagged(value);
            let callee = self.runtime_ref(symbol, RuntimeSig::ValueRefcount)?;
            self.b.ins().call(callee, &[tag_word, bits]);
            return Ok(());
        }
        // `ceiling` is the first count a release does not decrement inline:
        // the immortal count for a string, and the lower flag for an object.
        let (release, offset, ceiling) = match ty {
            Ty::Str | Ty::Bytes => (
                "nvs_str_release",
                nvs_runtime::REFCOUNT_OFFSET,
                Some(IMMORTAL_REFCOUNT_I64),
            ),
            Ty::Object => (
                "nvs_object_release",
                nvs_runtime::OBJ_REFCOUNT_OFFSET,
                Some(OBJECT_FLAGS_I64),
            ),
            Ty::Array => (
                "nvs_array_release",
                nvs_runtime::ARRAY_REFCOUNT_OFFSET,
                None,
            ),
            // An internal-consistency check on `nvs-ir`, not on the language,
            // which is why it is an `Internal` rather than an `Unsupported`:
            // the rows above are exactly `nvs_ir::ty::Ty::is_refcounted`'s,
            // with `Ty::Tagged` taken out of line by the branch above, and
            // every other representation is a scalar with no reference to
            // count. `InstKind::Retain`/`Release` is the only producer of an
            // arrival here and `nvs-ir` emits one only behind that predicate,
            // so no program reaches this arm and no item on `bun nv holes`'s
            // worklist could close it. An arrival is a site in `nvs-ir` that
            // emitted a refcount operation without asking the predicate first
            // — which is the trap `docs/agent/playbook.md` records under a
            // *widened* operand, where a decision phrased as the negation of
            // "this is a string" survives the widening and starts releasing
            // plain integers.
            other => {
                return Err(internal(&format!(
                    "a refcount operation on representation {other:?}"
                )));
            }
        };
        // A landing block runs only on an error, so its release stays one call:
        // inline there, it would double the compiled code it adds.
        if !retain && self.landing_status.is_some() {
            return self.emit_release_call(value, ty);
        }
        let offset =
            i32::try_from(offset).map_err(|_| internal("a reference count past a 2 GiB offset"))?;
        let done = self.b.create_block();
        let present = self.b.create_block();
        // A null payload is `null`, which has no count.
        self.b.ins().brif(value, present, &[], done, &[]);
        self.b.switch_to_block(present);
        let count = self.b.ins().load(types::I64, trusted(), value, offset);
        if !retain {
            // One unsigned compare picks the counts a decrement leaves above
            // zero: 2 up to one below the ceiling for a string or an object,
            // and anything from 2 for an array. A count of one, an immortal
            // one and a revoked object's go to the entry, which sees the count
            // unchanged and is the only place a value is freed.
            let above_one = if let Some(ceiling) = ceiling {
                let shifted = self.b.ins().iadd_imm_s(count, -2);
                self.b
                    .ins()
                    .icmp_imm_s(IntCC::UnsignedLessThan, shifted, ceiling.wrapping_sub(2))
            } else {
                self.b
                    .ins()
                    .icmp_imm_s(IntCC::UnsignedGreaterThan, count, 1)
            };
            let decrement = self.b.create_block();
            let call = self.b.create_block();
            self.b.set_cold_block(call);
            self.b.ins().brif(above_one, decrement, &[], call, &[]);
            self.b.switch_to_block(decrement);
            let dropped = self.b.ins().iadd_imm_s(count, -1);
            self.b.ins().store(trusted(), dropped, value, offset);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(call);
            let callee = self.runtime_ref(release, RuntimeSig::Refcount)?;
            self.b.ins().call(callee, &[value]);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(done);
            return Ok(());
        }
        // A string's or an object's immortal header is never written: it may
        // sit in a unit's read-only data. A revoked object's count is bumped
        // like any other, and its flag stays in place.
        if ceiling.is_some() {
            let bump = self.b.create_block();
            let is_immortal = self
                .b
                .ins()
                .icmp_imm_s(IntCC::Equal, count, IMMORTAL_REFCOUNT_I64);
            self.b.ins().brif(is_immortal, done, &[], bump, &[]);
            self.b.switch_to_block(bump);
        }
        // The entry's `checked_add` cannot fail either: every reference is a
        // word in memory, so no count comes near the top of the address space.
        let bumped = self.b.ins().iadd_imm_s(count, 1);
        self.b.ins().store(trusted(), bumped, value, offset);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
        Ok(())
    }

    /// A release of one refcounted value as one call, for a block that runs
    /// only on an error. A null payload is `null`, which each entry accepts.
    fn emit_release_call(&mut self, value: Value, ty: Ty) -> Result<(), CodegenError> {
        let symbol = match ty {
            Ty::Tagged => return self.emit_refcount(false, value, ty),
            Ty::Str | Ty::Bytes => "nvs_str_release",
            Ty::Object => "nvs_object_release",
            Ty::Array => "nvs_array_release",
            other => {
                return Err(internal(&format!(
                    "a release call on representation {other:?}"
                )));
            }
        };
        let callee = self.runtime_ref(symbol, RuntimeSig::Refcount)?;
        self.b.ins().call(callee, &[value]);
        Ok(())
    }

    /// `rule:errors/propagation`'s compare-and-branch: on a non-`OK` status, take the
    /// instruction's error edge; otherwise carry on in a fresh block.
    ///
    /// `on_error` is [`nvs_ir::ir::Inst::on_error`] — the landing block the IR
    /// built for this exact program point, carrying the frame's cleanup and
    /// the decision between propagating and entering a `catch`. The status
    /// travels there as that block's one parameter.
    ///
    /// `None` is an internal-consistency check rather than a shape: an
    /// instruction that returns a status carries a landing block, whatever
    /// that status can be, because a `FATAL` and an `EXITED` leave the frame
    /// too and leaving them no cleanup path leaked every local it held.
    /// `Inst::on_error` is that rule's one home, and `nvs_ir::lower` emits
    /// every such instruction through `Lowering::emit_fallible`, so an arrival
    /// here is a `nvs-ir` site that used the plain `Lowering::emit` for one of
    /// them.
    fn emit_status_check(
        &mut self,
        status: Value,
        on_error: Option<BlockId>,
    ) -> Result<Block, CodegenError> {
        self.emit_status_check_releasing(status, on_error, None)
    }

    /// [`Self::emit_status_check`], with one object released on the error edge
    /// before the landing block runs: the reference an instruction's own result
    /// owns when the instruction fails after it allocated that result.
    fn emit_status_check_releasing(
        &mut self,
        status: Value,
        on_error: Option<BlockId>,
        release: Option<Value>,
    ) -> Result<Block, CodegenError> {
        let Some(landing) = on_error else {
            return Err(internal(
                "a status-returning instruction with no error edge",
            ));
        };
        let failed = self
            .b
            .ins()
            .icmp_imm_s(IntCC::NotEqual, status, i64::from(OK));
        let cont = self.b.create_block();
        let target = self.block(landing)?;
        let args = [codegen::ir::BlockArg::Value(status)];
        match release {
            None => {
                self.b.ins().brif(failed, target, &args, cont, &[]);
            }
            Some(object) => {
                let unwind = self.b.create_block();
                self.b.ins().brif(failed, unwind, &[], cont, &[]);
                self.b.switch_to_block(unwind);
                let callee = self.runtime_ref("nvs_object_release", RuntimeSig::Refcount)?;
                self.b.ins().call(callee, &[object]);
                self.b.ins().jump(target, &args);
            }
        }
        self.b.switch_to_block(cont);
        Ok(cont)
    }

    // -- terminators --------------------------------------------------------

    fn emit_terminator(&mut self, cur: Block, block: &BasicBlock) -> Result<(), CodegenError> {
        match &block.term {
            Terminator::Return(None) => {
                self.store_tag_and_bits(self.out_p, 0, Tag::Null, None)?;
                self.emit_debug_return()?;
                let ok = self.b.ins().iconst(types::I32, i64::from(OK));
                self.emit_return(ok);
            }
            Terminator::Return(Some(id)) => {
                let (value, ty) = self.value(*id)?;
                self.store_value(self.out_p, 0, value, ty)?;
                self.emit_debug_return()?;
                let ok = self.b.ins().iconst(types::I32, i64::from(OK));
                self.emit_return(ok);
            }
            Terminator::Jump(target) => {
                let args = self.phi_args(block.id, *target)?;
                let target = self.block(*target)?;
                self.b.ins().jump(target, &args);
            }
            Terminator::Branch {
                cond,
                then_block,
                then_edge,
                else_block,
                else_edge,
            } => {
                let (cond, _) = self.value(*cond)?;
                let then_args = self.phi_args(block.id, *then_block)?;
                let else_args = self.phi_args(block.id, *else_block)?;
                let then_target = self.block(*then_block)?;
                let else_target = self.block(*else_block)?;
                let probed = self.emit_edge_probe_check()?;
                self.b
                    .ins()
                    .brif(cond, then_target, &then_args, else_target, &else_args);

                // The slow side: the same branch, with a probe on each edge.
                let then_slow = self.b.create_block();
                let else_slow = self.b.create_block();
                self.b.switch_to_block(probed);
                self.b.ins().brif(cond, then_slow, &[], else_slow, &[]);
                for (slow, edge, target, args) in [
                    (then_slow, then_edge, then_target, &then_args),
                    (else_slow, else_edge, else_target, &else_args),
                ] {
                    self.b.switch_to_block(slow);
                    self.emit_edge_probe(edge.index())?;
                    self.b.ins().jump(target, args);
                }
            }
            // A compare chain, not a jump table. Correct for any case set —
            // the IR deliberately does not require a dense or sorted one —
            // and its one producer keeps the arms few (one per `yield` in a
            // generator, plus the entry and the exhausted arm). A `br_table`
            // over a dense case set is one of the crate's known gaps.
            Terminator::Switch {
                value,
                arms,
                default,
                default_edge: _,
            } => {
                let (value, _) = self.value(*value)?;
                for (case, target, _) in arms {
                    let hit = self.b.ins().icmp_imm_s(IntCC::Equal, value, *case);
                    let args = self.phi_args(block.id, *target)?;
                    let target = self.block(*target)?;
                    let next = self.b.create_block();
                    self.b.ins().brif(hit, target, &args, next, &[]);
                    self.b.switch_to_block(next);
                }
                let args = self.phi_args(block.id, *default)?;
                let target = self.block(*default)?;
                self.b.ins().jump(target, &args);
            }
            Terminator::Throw {
                value,
                source,
                landing,
            } => {
                let (thrown, ty) = self.value(*value)?;
                if !matches!(ty, Ty::Object) {
                    return Err(internal("a `throw` of something that is not an object"));
                }
                // The throw's own site, or the zero word where this raise is
                // not one — the same nullable carrier a record producer takes,
                // materialized by `InstKind::SourceConst` in this very block.
                let site = match source {
                    Some(source) => self.value(*source)?.0,
                    None => self.b.ins().iconst(types::I64, 0),
                };
                // Ownership of the exception transfers to the context here —
                // `nvs_ir::lower` already retained an aliasing operand.
                let callee = self.runtime_ref("nvs_raise", RuntimeSig::Raise)?;
                self.b.ins().call(callee, &[self.ctx_p, thrown, site]);
                let status = self.b.ins().iconst(types::I32, i64::from(THROWN));
                let target = self.block(*landing)?;
                self.b
                    .ins()
                    .jump(target, &[codegen::ir::BlockArg::Value(status)]);
            }
            Terminator::Propagate { frame } => {
                let status = self.landing_status()?;
                match (&frame.at, frame.bytes_before_line()) {
                    (Some(site), Some(label))
                        if line_is_placed(self.through_table, self.f, site) =>
                    {
                        let (address, len) = self.emit_owned_bytes(label)?;
                        let line = self.placed_line(site)?;
                        let callee =
                            self.runtime_ref("nvs_trace_push_line", RuntimeSig::TracePushLine)?;
                        self.b
                            .ins()
                            .call(callee, &[self.ctx_p, address, len, line, status]);
                    }
                    _ => {
                        let (address, len) = self.emit_owned_bytes(frame.bytes())?;
                        let callee =
                            self.runtime_ref("nvs_trace_push", RuntimeSig::ProbeCallExit)?;
                        self.b
                            .ins()
                            .call(callee, &[self.ctx_p, address, len, status]);
                    }
                }
                self.emit_return(status);
            }
            Terminator::Catch { handler, onward } => {
                let status = self.landing_status()?;
                // Only a `THROWN` is catchable: `rule:errors/escalation-ladder` keeps a `FATAL` out
                // of every `catch`, at the type level in the language and by
                // this comparison in the generated code. The other edge is a
                // landing block of `nvs-ir`'s own — it ends in `Propagate`, so
                // it takes the status as its one parameter exactly as this
                // block did — and the frame's locals are released there rather
                // than here, which is why this arm builds no block of its own.
                let caught = self
                    .b
                    .ins()
                    .icmp_imm_s(IntCC::Equal, status, i64::from(THROWN));
                let args = self.phi_args(block.id, *handler)?;
                let target = self.block(*handler)?;
                let onward = self.block(*onward)?;
                self.b.ins().brif(
                    caught,
                    target,
                    &args,
                    onward,
                    &[codegen::ir::BlockArg::Value(status)],
                );
            }
            // No reachable target: the arms above are every variant of
            // `nvs_ir::ir::Terminator` — `Return` in both its shapes,
            // `Jump`, `Branch`, `Switch`, `Throw`, and the pair a landing
            // block ends in, `Propagate` and `Catch`. `crate::lower` is that
            // enum's only producer and every block it builds ends in one of
            // them, so no program reaches here and this is an `Internal`
            // rather than an `Unsupported`: it names no shape the language
            // refuses, and an item on `bun nv holes`'s worklist could never
            // close it. The arm exists because that enum is `#[non_exhaustive]`
            // and this is a downstream crate, so the compiler asks for it
            // whether or not a variant is missing; that is also what makes it
            // worth a comment rather than a `matches!` the reader can count
            // for themselves. A variant added to `nvs-ir` therefore surfaces
            // here at run time rather than as a build failure — which is the
            // one thing the roster above cannot enforce, and the reason the
            // arm stays.
            other => {
                return Err(internal(&format!("the terminator {other:?}")));
            }
        }
        let _ = cur;
        Ok(())
    }

    /// The status parameter of the landing block being emitted.
    fn landing_status(&self) -> Result<Value, CodegenError> {
        self.landing_status
            .ok_or_else(|| internal("a landing terminator outside a landing block"))
    }

    /// The values `pred`'s jump into `succ` supplies for `succ`'s phis, in
    /// block-parameter order.
    ///
    /// A phi's `incoming` list is keyed by the *IR* block a value arrived
    /// from, which is the block whose terminator this is — not the Cranelift
    /// block that terminator physically ends up in, since a status check or a
    /// flag probe may have split it.
    fn phi_args(
        &self,
        pred: BlockId,
        succ: BlockId,
    ) -> Result<Vec<codegen::ir::BlockArg>, CodegenError> {
        let count = *self
            .phi_counts
            .get(&succ.index())
            .ok_or_else(|| internal("a jump to a block with no recorded phi count"))?;
        let block = self
            .f
            .blocks
            .iter()
            .find(|b| b.id.index() == succ.index())
            .ok_or_else(|| internal("a jump to a block that does not exist"))?;

        let mut args = Vec::with_capacity(count);
        for inst in &block.insts[..count] {
            let InstKind::Phi { incoming } = &inst.kind else {
                return Err(internal("a non-phi in a block's leading phi run"));
            };
            let (_, id) = incoming
                .iter()
                .find(|(from, _)| from.index() == pred.index())
                .ok_or_else(|| internal("a phi with no incoming value for a real predecessor"))?;
            let (value, _) = self.value(*id)?;
            args.push(codegen::ir::BlockArg::Value(value));
        }
        Ok(args)
    }

    // -- the 16-byte Value boundary -----------------------------------------

    /// Materializes a native value into a [`nvs_runtime::Value`] at
    /// `base + offset`.
    fn store_value(
        &mut self,
        base: Value,
        offset: i32,
        value: Value,
        ty: Ty,
    ) -> Result<(), CodegenError> {
        // A tagged value already *is* the two halves of a `Value`, so it is
        // written as those two words rather than through `tag_of` — see
        // `crate::ty::clif_ty`. Storing the whole low word (not just the tag
        // byte) is what keeps the seven padding bytes zero, which is the
        // struct's own `repr(C)` shape.
        //
        // A `decimal` takes the same path because it is the same sixteen
        // bytes, and *must*: those seven bytes are not padding for one, they
        // carry its scale, its sign and a third of its mantissa
        // (`nvs_runtime::decimal`).
        if matches!(ty, Ty::Tagged | Ty::Decimal) {
            let (tag_word, bits) = self.split_tagged(value);
            let tag_offset = offset
                + i32::try_from(NvsValue::TAG_OFFSET).map_err(|_| internal("a tag past i32"))?;
            let bits_offset = offset
                + i32::try_from(NvsValue::BITS_OFFSET)
                    .map_err(|_| internal("a payload past i32"))?;
            self.b.ins().store(trusted(), tag_word, base, tag_offset);
            self.b.ins().store(trusted(), bits, base, bits_offset);
            return Ok(());
        }
        if ty == Ty::ClassDesc {
            let tag_offset = offset
                + i32::try_from(NvsValue::TAG_OFFSET).map_err(|_| internal("a tag past i32"))?;
            let bits_offset = offset
                + i32::try_from(NvsValue::BITS_OFFSET)
                    .map_err(|_| internal("a payload past i32"))?;
            let tag_word = self.class_tag_word(value);
            self.b.ins().store(trusted(), tag_word, base, tag_offset);
            self.b.ins().store(trusted(), value, base, bits_offset);
            return Ok(());
        }
        let tag = tag_of(ty)?;
        let bits = match ty {
            // The payload is a `u64`; a `bool` occupies one byte of it, so the
            // other seven are zeroed rather than left as whatever the register
            // happened to hold.
            Ty::Bool => Some(self.b.ins().uextend(types::I64, value)),
            // Stored at its own type: the payload slot is eight bytes either
            // way, so a float needs no bitcast to reach it.
            Ty::Float => Some(value),
            _ => Some(value),
        };
        self.store_tag_and_bits(base, offset, tag, bits)
    }

    /// The tag word of a [`Ty::ClassDesc`] word: `Tag::Class` for a
    /// descriptor, and `Tag::Null` for the zero word of a `?class<T>`
    /// (`rule:types/class-reference`, *At run time*). One compare and one
    /// `select`; a non-nullable word is never zero, so it always takes the first.
    fn class_tag_word(&mut self, word: Value) -> Value {
        let is_zero = self.b.ins().icmp_imm_u(IntCC::Equal, word, 0);
        let null = self.b.ins().iconst(types::I64, i64::from(Tag::Null as u8));
        let class = self.b.ins().iconst(types::I64, i64::from(Tag::Class as u8));
        self.b.ins().select(is_zero, null, class)
    }

    /// A [`Ty::Tagged`] value's two halves: the tag word and the payload.
    ///
    /// The one place `isplit` is written, so the "low half is the tag word"
    /// convention [`crate::ty::clif_ty`] states has a single reader.
    fn split_tagged(&mut self, value: Value) -> (Value, Value) {
        let (tag_word, bits) = self.b.ins().isplit(value);
        (tag_word, bits)
    }

    /// The inverse of [`Self::split_tagged`]: one [`Ty::Tagged`] register pair
    /// from a tag word and a payload.
    ///
    /// `tag_word` must be zero-extended from the tag byte — see
    /// [`crate::ty::clif_ty`] for why every producer holds that.
    fn join_tagged(&mut self, tag_word: Value, bits: Value) -> Value {
        self.b.ins().iconcat(tag_word, bits)
    }

    /// [`Self::store_value`] for an object argument the checker proved as a
    /// `Core\Arr` member's callback: the tag word also carries
    /// [`NvsValue::PROVEN_CALLABLE_BIT`], which `nvs_runtime::call_callable`
    /// reads to skip the check of each call.
    fn store_proven_callable(
        &mut self,
        base: Value,
        offset: i32,
        value: Value,
    ) -> Result<(), CodegenError> {
        let tag_offset =
            offset + i32::try_from(NvsValue::TAG_OFFSET).map_err(|_| internal("a tag past i32"))?;
        let bits_offset = offset
            + i32::try_from(NvsValue::BITS_OFFSET).map_err(|_| internal("a payload past i32"))?;
        let word = u64::from(Tag::Object as u8) | NvsValue::PROVEN_CALLABLE_BIT;
        let tag_word = self.b.ins().iconst(types::I64, word.cast_signed());
        self.b.ins().store(trusted(), tag_word, base, tag_offset);
        self.b.ins().store(trusted(), value, base, bits_offset);
        Ok(())
    }

    fn store_tag_and_bits(
        &mut self,
        base: Value,
        offset: i32,
        tag: Tag,
        bits: Option<Value>,
    ) -> Result<(), CodegenError> {
        let tag_offset =
            offset + i32::try_from(NvsValue::TAG_OFFSET).map_err(|_| internal("a tag past i32"))?;
        let bits_offset = offset
            + i32::try_from(NvsValue::BITS_OFFSET).map_err(|_| internal("a payload past i32"))?;

        // The whole low **word**, not just the tag byte: the seven bytes
        // beside it are a `decimal`'s scale, sign and mantissa-low
        // (`nvs_runtime::decimal`), so `Self::load_value` has to be able to
        // read them back for a tagged slot that turns out to hold one. Writing
        // the word here is what makes them zero for every other tag, which is
        // the invariant that read depends on — and an `I64` store costs no
        // more here than a tag-byte one would.
        let tag_value = self.b.ins().iconst(types::I64, i64::from(tag as u8));
        self.b.ins().store(trusted(), tag_value, base, tag_offset);
        let bits = match bits {
            Some(bits) => bits,
            None => self.b.ins().iconst(types::I64, 0),
        };
        self.b.ins().store(trusted(), bits, base, bits_offset);
        Ok(())
    }

    /// Reads a native value back out of a [`nvs_runtime::Value`] at
    /// `base + offset`.
    ///
    /// The tag is *not* re-checked: every helper already validates its own
    /// arguments' tags and returns `FATAL` on a mismatch — see
    /// `nvs_runtime::helpers`' own docs for why that check lives there — and a
    /// well-typed program cannot produce one here by construction.
    fn load_value(&mut self, base: Value, offset: i32, ty: Ty) -> Result<Value, CodegenError> {
        let bits_offset = offset
            + i32::try_from(NvsValue::BITS_OFFSET).map_err(|_| internal("a payload past i32"))?;
        Ok(match ty {
            Ty::Bool => {
                let wide = self.b.ins().load(types::I64, trusted(), base, bits_offset);
                self.b.ins().ireduce(types::I8, wide)
            }
            Ty::Float => self.b.ins().load(types::F64, trusted(), base, bits_offset),
            Ty::Void => return Err(internal("reading a value of representation `void`")),
            // Both halves, as the register pair `crate::ty::clif_ty`
            // describes. The low half is read as a whole **word** rather than
            // as the tag byte alone: a tagged slot may hold a `decimal`, whose
            // scale, sign and mantissa-low live in the seven bytes beside the
            // tag (`nvs_runtime::decimal`). Every producer writes that word in
            // full — `Self::store_tag_and_bits` here, `Value`'s own `repr(C)`
            // in the runtime — so those bytes are zero for every other tag and
            // reading them costs nothing.
            Ty::Tagged | Ty::Decimal => {
                let tag_offset = offset
                    + i32::try_from(NvsValue::TAG_OFFSET)
                        .map_err(|_| internal("a tag past i32"))?;
                let low = self.b.ins().load(types::I64, trusted(), base, tag_offset);
                let high = self.b.ins().load(types::I64, trusted(), base, bits_offset);
                self.join_tagged(low, high)
            }
            _ => self.b.ins().load(types::I64, trusted(), base, bits_offset),
        })
    }

    // -- imports ------------------------------------------------------------

    fn runtime_ref(
        &mut self,
        symbol: &'static str,
        sig: RuntimeSig,
    ) -> Result<codegen::ir::FuncRef, CodegenError> {
        if let Some(reference) = self.frefs.get(symbol) {
            return Ok(*reference);
        }
        let signature = match sig {
            RuntimeSig::Helper => &self.sigs.helper,
            RuntimeSig::HelperVariadic => &self.sigs.helper_variadic,
            RuntimeSig::Safepoint => &self.sigs.safepoint,
            RuntimeSig::DebugSite => &self.sigs.debug_site,
            RuntimeSig::DebugReturn => &self.sigs.debug_return,
            RuntimeSig::DebugThrow => &self.sigs.debug_throw,
            RuntimeSig::StackCheck => &self.sigs.stack_check,
            RuntimeSig::Deprecated => &self.sigs.deprecated,
            RuntimeSig::Probe => &self.sigs.probe,
            RuntimeSig::ProbeCall => &self.sigs.probe_call,
            RuntimeSig::ProbeCallExit => &self.sigs.probe_call_exit,
            RuntimeSig::TracePushLine => &self.sigs.trace_push_line,
            RuntimeSig::CopyCount => &self.sigs.copy_count,
            RuntimeSig::Revoke => &self.sigs.revoke,
            RuntimeSig::IsRevoked => &self.sigs.is_revoked,
            RuntimeSig::ThrowRevoked => &self.sigs.throw_revoked,
            RuntimeSig::StrConcat => &self.sigs.str_concat,
            RuntimeSig::StrAppendParts => &self.sigs.str_append_parts,
            RuntimeSig::PtrEq => &self.sigs.ptr_eq,
            RuntimeSig::ArrayConstant => &self.sigs.array_constant,
            RuntimeSig::FloatPow => &self.sigs.float_pow,
            RuntimeSig::Refcount => &self.sigs.refcount,
            RuntimeSig::ValueRefcount => &self.sigs.value_refcount,
            RuntimeSig::PtrToPtr => &self.sigs.ptr_to_ptr,
            RuntimeSig::Raise => &self.sigs.raise,
            RuntimeSig::RaiseNew => &self.sigs.raise_new,
            RuntimeSig::RaiseSite => &self.sigs.raise_site,
            RuntimeSig::ClassTest => &self.sigs.class_test,
            RuntimeSig::ClassMethod => &self.sigs.class_method,
            RuntimeSig::SlotGet => &self.sigs.slot_get,
            RuntimeSig::SlotProbe => &self.sigs.slot_probe,
            RuntimeSig::KeyGet => &self.sigs.key_get,
            RuntimeSig::KeySet => &self.sigs.key_set,
            RuntimeSig::SlotSet => &self.sigs.slot_set,
            RuntimeSig::ArrayNew => &self.sigs.array_new,
            RuntimeSig::ArraySet => &self.sigs.array_set,
            RuntimeSig::ArraySetIndex => &self.sigs.array_set_index,
            RuntimeSig::ArrayAppend => &self.sigs.array_append,
            RuntimeSig::ArraySpread => &self.sigs.array_spread,
            RuntimeSig::ArrayUnset => &self.sigs.array_unset,
            RuntimeSig::ArrayNextSlot => &self.sigs.array_next_slot,
            RuntimeSig::ArrayKeyAt => &self.sigs.array_key_at,
            RuntimeSig::ArrayValueAt => &self.sigs.array_value_at,
        };
        let id = self
            .module
            .declare_function(symbol, Linkage::Import, signature)
            .map_err(|source| CodegenError::Cranelift {
                function: self.f.name.to_string(),
                source: Box::new(source),
            })?;
        let reference = self.module.declare_func_in_func(id, self.b.func);
        self.frefs.insert(symbol, reference);
        Ok(reference)
    }
}

/// Which form a call's target takes: a `FuncRef` Cranelift relocates, or a
/// code address computed at run time.
///
/// The two differ in exactly one instruction. Everything `rule:errors/propagation` asks of a
/// call site — the argument slots, both probes, the status check, the landing
/// block — is identical, which is why `Self::emit_invoke_at` takes this rather
/// than there being a second call path.
#[derive(Clone, Copy)]
enum Callee {
    Direct(codegen::ir::FuncRef),
    Indirect(Value),
}

/// Which of [`Signatures`]' shapes a runtime symbol has.
#[derive(Clone, Copy)]
enum RuntimeSig {
    Helper,
    HelperVariadic,
    Safepoint,
    DebugSite,
    DebugReturn,
    DebugThrow,
    StackCheck,
    Deprecated,
    Probe,
    ProbeCall,
    ProbeCallExit,
    TracePushLine,
    CopyCount,
    Revoke,
    IsRevoked,
    ThrowRevoked,
    StrConcat,
    StrAppendParts,
    PtrEq,
    ArrayConstant,
    FloatPow,
    Refcount,
    ValueRefcount,
    PtrToPtr,
    Raise,
    RaiseNew,
    RaiseSite,
    ClassTest,
    ClassMethod,
    SlotGet,
    SlotProbe,
    SlotSet,
    KeyGet,
    KeySet,
    ArrayNew,
    ArraySet,
    ArraySetIndex,
    ArrayAppend,
    ArraySpread,
    ArrayUnset,
    ArrayNextSlot,
    ArrayKeyAt,
    ArrayValueAt,
}

/// The symbol name `nvs-runtime` exports for one [`Helper`] tag.
///
/// This mapping is why `nvs-codegen` exists as the crate that depends on both:
/// `nvs-runtime` deliberately does not know `nvs_ir::Helper`, and `nvs-ir`
/// deliberately does not know a symbol name.
///
/// # Errors
///
/// An internal [`CodegenError`] for a variant with no row here.
pub fn helper_symbol(helper: Helper) -> Result<&'static str, CodegenError> {
    Ok(match helper {
        Helper::IntToString => "nvs_int_to_string",
        Helper::UintToString => "nvs_uint_to_string",
        Helper::FloatToString => "nvs_float_to_string",
        Helper::BoolToString => "nvs_bool_to_string",
        Helper::ClassDescName => "nvs_class_desc_name",
        Helper::ClassConstant => "nvs_class_constant",
        Helper::TypeCheckFailed => "nvs_type_check_failed",
        Helper::CovariantRejected => "nvs_covariant_rejected",
        Helper::CovariantPropertyChecked => "nvs_covariant_property_checked",
        Helper::RestrictedErasedAct => "nvs_restricted_erased_act",
        Helper::LateInitRunning => "nvs_late_init_running",
        Helper::IntTruthy => "nvs_int_truthy",
        Helper::UintTruthy => "nvs_uint_truthy",
        Helper::FloatTruthy => "nvs_float_truthy",
        Helper::StrTruthy => "nvs_str_truthy",
        Helper::EchoStr => "nvs_echo_str",
        Helper::EchoValue => "nvs_echo_value",
        Helper::EchoMarkup => "nvs_echo_markup",
        Helper::Exit => "nvs_exit",
        Helper::SingleValueMismatch => "nvs_single_value_mismatch",
        Helper::PropertyPathValid => "nvs_property_path_valid",
        Helper::PropertyPathMismatch => "nvs_property_path_mismatch",
        Helper::StringHolesValid => "nvs_string_holes_valid",
        Helper::StringHolesMismatch => "nvs_string_holes_mismatch",
        Helper::CloneOperandNotAnObject => "nvs_clone_not_an_object",
        Helper::CloneGuard => "nvs_clone_guard",
        Helper::FinishReplaces => "nvs_finish_replaces",
        Helper::RefuseSecretWalk => "nvs_refuse_secret_walk",
        Helper::WidenShape => "nvs_widen_shape",
        Helper::AddedHas => "nvs_added_has",
        Helper::AddedGet => "nvs_added_get",
        Helper::AddedSet => "nvs_added_set",
        Helper::Identical => "nvs_value_identical",
        Helper::NumericEq => "nvs_numeric_eq",
        Helper::NumericLt => "nvs_numeric_lt",
        Helper::NumericCmp => "nvs_numeric_cmp",
        Helper::NumericLtEq => "nvs_numeric_lt_eq",
        Helper::ValueLt => "nvs_value_lt",
        Helper::ValueLtEq => "nvs_value_lt_eq",
        Helper::ValueCmp => "nvs_value_cmp",
        Helper::ValueAdd => "nvs_value_add",
        Helper::ValueSub => "nvs_value_sub",
        Helper::ValueMul => "nvs_value_mul",
        Helper::ValueDiv => "nvs_value_div",
        Helper::ValueMod => "nvs_value_mod",
        Helper::ValuePow => "nvs_value_pow",
        Helper::ValueBitAnd => "nvs_value_bit_and",
        Helper::ValueBitOr => "nvs_value_bit_or",
        Helper::ValueBitXor => "nvs_value_bit_xor",
        Helper::ValueShl => "nvs_value_shl",
        Helper::ValueShr => "nvs_value_shr",
        Helper::ValueNeg => "nvs_value_neg",
        Helper::ValueBitNot => "nvs_value_bit_not",
        Helper::ValueIndexGet => "nvs_value_index_get",
        Helper::ValueIndexOptionalGet => "nvs_value_index_optional_get",
        Helper::ValueToArrayKey => "nvs_value_to_array_key",
        Helper::SecretEq => "nvs_secret_eq",
        Helper::CallCallable => "nvs_call_callable",
        Helper::CallCallableProven => "nvs_call_callable_proven",
        Helper::CallCallableArray => "nvs_call_callable_array",
        Helper::CallErasedMethod => "nvs_call_erased_method",
        Helper::BindCallable => "nvs_callable_bind",
        Helper::BytesTruthy => "nvs_bytes_truthy",
        Helper::ArrayTruthy => "nvs_array_truthy",
        Helper::ValueTruthy => "nvs_value_truthy",
        Helper::ArrayWriteThrough => "nvs_array_write_through",
        Helper::ArrayStrAppendThrough => "nvs_array_str_append_through",
        Helper::ArrayUnsetThrough => "nvs_array_unset_through",
        Helper::ArrayInoutWrite => "nvs_array_inout_write",
        Helper::GuardKeyPath => "nvs_guard_key_path",
        Helper::IntToUint => "nvs_int_to_uint",
        Helper::UintToInt => "nvs_uint_to_int",
        Helper::RangeLast => "nvs_range_last",
        Helper::IntToFloat => "nvs_int_to_float",
        Helper::UintToFloat => "nvs_uint_to_float",
        Helper::FloatToInt => "nvs_float_to_int",
        Helper::FloatToUint => "nvs_float_to_uint",
        Helper::StrToInt => "nvs_str_to_int",
        Helper::StrToUint => "nvs_str_to_uint",
        Helper::StrToFloat => "nvs_str_to_float",
        Helper::BytesToString => "nvs_bytes_to_string",
        Helper::ToIntOrNull => "nvs_to_int_or_null",
        Helper::ToUintOrNull => "nvs_to_uint_or_null",
        Helper::ToFloatOrNull => "nvs_to_float_or_null",
        Helper::ToStringOrNull => "nvs_to_string_or_null",
        Helper::ToBytesOrNull => "nvs_to_bytes_or_null",
        Helper::TaggedToString => "nvs_tagged_to_string",
        Helper::TaggedAsString => "nvs_tagged_as_string",
        Helper::TaggedToInt => "nvs_tagged_to_int",
        Helper::TaggedToUint => "nvs_tagged_to_uint",
        Helper::TaggedToFloat => "nvs_tagged_to_float",
        Helper::TaggedWidenToFloat => "nvs_tagged_widen_to_float",
        Helper::TaggedToBytes => "nvs_tagged_to_bytes",
        Helper::ToArrayOf => "nvs_to_array_of",
        Helper::ToArrayOfOrNull => "nvs_to_array_of_or_null",
        Helper::ToEnumKeyed => "nvs_to_enum_keyed",
        Helper::ToEnumKeyedOrNull => "nvs_to_enum_keyed_or_null",
        Helper::KeyAsCase => "nvs_key_as_case",
        Helper::DecimalTruthy => "nvs_decimal_truthy",
        Helper::DecimalAdd => "nvs_decimal_add",
        Helper::DecimalSub => "nvs_decimal_sub",
        Helper::DecimalMul => "nvs_decimal_mul",
        Helper::DecimalDiv => "nvs_decimal_div",
        Helper::DecimalMod => "nvs_decimal_mod",
        Helper::DecimalNeg => "nvs_decimal_neg",
        Helper::DecimalEq => "nvs_decimal_eq",
        Helper::DecimalLt => "nvs_decimal_lt",
        Helper::DecimalLtEq => "nvs_decimal_lt_eq",
        Helper::DecimalCmp => "nvs_decimal_cmp",
        Helper::ToDecimal => "nvs_to_decimal",
        Helper::ToDecimalOrNull => "nvs_to_decimal_or_null",
        Helper::DecimalToInt => "nvs_decimal_to_int",
        Helper::DecimalToUint => "nvs_decimal_to_uint",
        Helper::DecimalToFloat => "nvs_decimal_to_float",
        Helper::DecimalToString => "nvs_decimal_to_string",
        // No reachable target, and for `Emitter::emit_terminator`'s catch-all's
        // reason exactly: every one of `nvs_ir::ir::Helper`'s variants has a
        // row above, `crate::lower` is the enum's only producer, and this arm
        // is here only because that enum is `#[non_exhaustive]` and this is a
        // downstream crate. So it is an `Internal` for the same reason that
        // one is — nothing a program can write arrives here, so nothing on
        // `bun nv holes`'s worklist could close it. The table is the whole
        // of the compiler's side of the runtime ABI — a helper added in
        // `nvs-ir` and given no symbol here is a linking question answered at
        // compile time by this arm, which is why it is worth keeping even
        // though nothing can reach it today.
        other => {
            return Err(internal(&format!("the runtime helper {other:?}")));
        }
    })
}

/// A human-readable name for an instruction this slice does not lower.
fn describe(kind: &InstKind) -> String {
    let what = match kind {
        InstKind::Call { .. } => "a resolved method call",
        InstKind::New { .. } => "`new`",
        InstKind::FieldGet { .. } => "a property read",
        InstKind::FieldSet { .. } => "a property write",
        InstKind::ClassTest { .. } => "`is`",
        InstKind::Concat { .. } => "`.` string concatenation",
        _ => "this instruction",
    };
    what.to_owned()
}
