//! The codec of a stub's types, so a file's lowered part is written to the store with no
//! process's ids in it and read by a new process (`crate::lower::reuse`), and of a program's
//! load view ([`Program::load_view`]), which is what a unit's loader reads of the program. A
//! start from the whole-program manifest decodes the view in place of lowering.
//!
//! Each type is written by `nvs_types::record`'s codec and its format: a value field by field,
//! a span as its file's index in a list the caller gives. A struct or an enum whose every field
//! can be written uses the macros, whose pattern names every field, so a new field does not
//! compile until it is written.
//!
//! **What a stub never holds fails the encode.** A [`Function`] with blocks, debug tables, loop
//! or form candidates, or no stub is not written, and nor is a [`ParamChecks`] with pending
//! types. A file whose part has one is a miss in the next process, and is lowered as now. Each
//! such field is written by hand below, so it too is named and cannot be forgotten. A
//! [`Class`] and a constant array are written whole. A default that names a class is written
//! by its label; only `nvs-codegen` resolves it to a descriptor, and a resolved one fails the
//! encode.
//!
//! **A form row's id is read back from [`crate::forms::ROWS`].** An id not on that list fails
//! the decode.

use nvs_diagnostics::SourceId;
use nvs_types::record::{Codec, Reader, Writer, codec_enum, codec_struct, codec_tuple};
use nvs_types::ty::TypeInterner;

use crate::copies::{Fix, KeptCopy, Reason};
use crate::effects::{Callees, Own, OwnedSlot, Summary, Touches};
use crate::forms::Recorded;
use crate::hand_cuts::{End, HandCut};
use crate::ir::{
    Class, ConstantRecipes, Enum, Function, Linked, ParamChecks, Program, PropertyDefault,
    ShapeCodec, SlotCheck, StaticProp, Stub,
};
use crate::rereads::{Reread, Row as RereadRow};
use crate::ty::{EnumRepr, Ty};

codec_enum!(Ty {
    0 => Bool,
    1 => Int,
    2 => Uint,
    3 => Float,
    4 => Decimal,
    5 => Null,
    6 => Void,
    7 => Object,
    8 => Str,
    9 => Bytes,
    10 => Array,
    11 => Tagged,
    12 => Enum(repr),
    13 => Ref,
    14 => ClassDesc,
});

codec_enum!(EnumRepr {
    0 => Int,
    1 => Uint,
});

codec_enum!(SlotCheck {
    0 => Any,
    1 => Repr(ty),
    2 => Values(ty, values),
    3 => Class(label),
    4 => Array(inner),
    5 => Shape(fields),
    6 => AnyOf(checks),
    7 => ClassRef(label),
    8 => Generic(inner),
});

codec_enum!(Touches {
    0 => Anything,
    1 => Slots(slots),
});

codec_struct!(OwnedSlot {
    is_static,
    class,
    name
});
codec_struct!(Summary {
    quiet_reads,
    quiet_writes,
    reports
});
codec_struct!(Own {
    own,
    callees,
    releases
});

/// Written as a `Vec<String>` is, so a record's bytes do not depend on how the names are kept.
impl Codec for Callees {
    fn put(&self, w: &mut Writer<'_>) {
        w.texts(self.iter().count(), self.iter());
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let names = Vec::<String>::take(r)?;
        Some(Callees::of(names.iter().map(String::as_str)))
    }
}

codec_enum!(Reason {
    0 => ReadAfterChange,
    1 => FailureAfterChange,
    2 => StillUsed,
    3 => SlotKept,
    4 => CalleeUnknown,
});

codec_struct!(Fix { moved, before });
codec_struct!(KeptCopy { span, reason, fix });

codec_enum!(RereadRow {
    0 => Cache,
    1 => Query,
    2 => File,
});
codec_struct!(Reread {
    first,
    second,
    row,
    subject,
});
codec_enum!(End {
    0 => Prefix,
    1 => Suffix,
});
codec_struct!(HandCut {
    cut,
    test,
    end,
    call,
    fix,
});

impl Codec for Recorded {
    fn put(&self, w: &mut Writer<'_>) {
        let Self {
            span,
            row,
            fast,
            info,
            fixable,
        } = self;
        span.put(w);
        row.to_owned().put(w);
        fast.put(w);
        info.put(w);
        fixable.put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let span = Codec::take(r)?;
        let id = String::take(r)?;
        let row = crate::forms::ROWS.iter().find(|row| row.id == id)?.id;
        let fast = Codec::take(r)?;
        let info = Codec::take(r)?;
        let fixable = Codec::take(r)?;
        Some(Self {
            span,
            row,
            fast,
            info,
            fixable,
        })
    }
}

codec_struct!(Linked {
    copies,
    forms,
    form_reads,
    summary,
    lent_to,
});

codec_struct!(Stub {
    ir,
    query_sites,
    copy_sites,
    extension_classes,
    constant_arrays,
    effects,
    linked,
    first_line,
});

codec_tuple!(ConstantRecipes(recipes));

impl Codec for ParamChecks {
    fn put(&self, w: &mut Writer<'_>) {
        let Self {
            classes,
            checks,
            pending,
        } = self;
        if !pending.is_empty() {
            w.fail();
            return;
        }
        classes.put(w);
        checks.put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            classes: Codec::take(r)?,
            checks: Codec::take(r)?,
            pending: Vec::new(),
        })
    }
}

impl Codec for Function {
    fn put(&self, w: &mut Writer<'_>) {
        let Self {
            name,
            params,
            ret,
            blocks,
            entry,
            stmt_spans,
            edge_spans,
            debug_slots,
            debug_returns_secret,
            debug_catches,
            param_checks,
            own_entry_loops,
            form_candidates,
            form_infos,
            stub,
        } = self;
        let Some(stub) = stub else {
            w.fail();
            return;
        };
        if !blocks.is_empty()
            || debug_slots.is_some()
            || !debug_catches.is_empty()
            || !own_entry_loops.is_empty()
            || !form_candidates.is_empty()
            || !form_infos.is_empty()
        {
            w.fail();
            return;
        }
        name.put(w);
        params.put(w);
        ret.put(w);
        entry.put(w);
        stmt_spans.put(w);
        edge_spans.put(w);
        debug_returns_secret.put(w);
        param_checks.put(w);
        stub.put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            name: Codec::take(r)?,
            params: Codec::take(r)?,
            ret: Codec::take(r)?,
            blocks: Vec::new(),
            entry: Codec::take(r)?,
            stmt_spans: Codec::take(r)?,
            edge_spans: Codec::take(r)?,
            debug_slots: None,
            debug_returns_secret: Codec::take(r)?,
            debug_catches: Vec::new(),
            param_checks: Codec::take(r)?,
            own_entry_loops: Vec::new(),
            form_candidates: Vec::new(),
            form_infos: Vec::new(),
            stub: Some(std::sync::Arc::new(Codec::take(r)?)),
        })
    }
}

/// A class's method row ([`crate::MethodEntry`]): its name, its label, two bits, and its
/// parameters' names and declared types.
/// Its shared strings and lists are written as a `String` and a `Vec` are.
type MethodRow = crate::MethodEntry;

fn put_method((name, label, first, second, params, types): &MethodRow, w: &mut Writer<'_>) {
    name.put(w);
    label.put(w);
    first.put(w);
    second.put(w);
    params.put(w);
    types.put(w);
}

fn take_method(r: &mut Reader<'_>) -> Option<MethodRow> {
    Some((
        Codec::take(r)?,
        Codec::take(r)?,
        Codec::take(r)?,
        Codec::take(r)?,
        Codec::take(r)?,
        Codec::take(r)?,
    ))
}

impl Codec for Class {
    fn put(&self, w: &mut Writer<'_>) {
        let Self {
            label,
            fields,
            field_reprs,
            secret_fields,
            secret_returns,
            secret_params,
            public_fields,
            protected_fields,
            readonly_fields,
            lateinit_fields,
            constants,
            attributes,
            field_types,
            field_classes,
            field_checks,
            conforms,
            methods,
            hooks,
            codec,
            db_codec,
            defaults,
            ctor_arity,
            is_callable,
            no_instances,
            parent,
        } = self;
        label.put(w);
        fields.put(w);
        field_reprs.put(w);
        secret_fields.put(w);
        secret_returns.put(w);
        secret_params.put(w);
        public_fields.put(w);
        protected_fields.put(w);
        readonly_fields.put(w);
        lateinit_fields.put(w);
        constants.put(w);
        attributes.put(w);
        field_types.put(w);
        field_classes.put(w);
        field_checks.put(w);
        conforms.put(w);
        methods.len().put(w);
        for method in methods {
            put_method(method, w);
        }
        hooks.put(w);
        codec.put(w);
        db_codec.put(w);
        defaults.put(w);
        ctor_arity.put(w);
        is_callable.put(w);
        no_instances.put(w);
        parent.put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let label = Codec::take(r)?;
        let fields = Codec::take(r)?;
        let field_reprs = Codec::take(r)?;
        let secret_fields = Codec::take(r)?;
        let secret_returns = Codec::take(r)?;
        let secret_params = Codec::take(r)?;
        let public_fields = Codec::take(r)?;
        let protected_fields = Codec::take(r)?;
        let readonly_fields = Codec::take(r)?;
        let lateinit_fields = Codec::take(r)?;
        let constants = Codec::take(r)?;
        let attributes = Codec::take(r)?;
        let field_types = Codec::take(r)?;
        let field_classes = Codec::take(r)?;
        let field_checks = Codec::take(r)?;
        let conforms = Codec::take(r)?;
        let count = usize::take(r)?;
        let mut methods = Vec::new();
        for _ in 0..count {
            methods.push(take_method(r)?);
        }
        let hooks = Codec::take(r)?;
        let codec = Codec::take(r)?;
        let db_codec = Codec::take(r)?;
        let defaults = Codec::take(r)?;
        Some(Self {
            label,
            fields,
            field_reprs,
            secret_fields,
            secret_returns,
            secret_params,
            public_fields,
            protected_fields,
            readonly_fields,
            lateinit_fields,
            constants,
            attributes,
            field_types,
            field_classes,
            field_checks,
            conforms,
            methods,
            hooks,
            codec,
            db_codec,
            defaults,
            ctor_arity: Codec::take(r)?,
            is_callable: Codec::take(r)?,
            no_instances: Codec::take(r)?,
            parent: Codec::take(r)?,
        })
    }
}

codec_enum!(PropertyDefault {
    0 => Value(value),
    1 => Class(label),
});
codec_struct!(ShapeCodec { key, fields });
codec_struct!(Enum {
    label,
    unsigned,
    cases,
});
codec_struct!(StaticProp {
    class,
    name,
    repr,
    default_value,
});

/// The version of a load view's format. It moves with every change to a type the view holds.
const VIEW_FORMAT: u32 = 1;

impl Program {
    /// What a unit's loader reads of this program, and nothing else: every function as a stub
    /// in program order, with its spans, parameter checks and recorded rows, and the classes,
    /// statics, shape codecs, enums and kept copies whole. The diagnostic tables of the passes
    /// after the link stay empty.
    ///
    /// `ir` gives a function's IR digest by its name. A function it does not name keeps the
    /// digest of its stub, or the zero digest, which no code record holds, so its key is never
    /// reused from the view.
    ///
    /// **What it spends:** a copy of the program's lowered parts with no instruction, for as
    /// long as the caller holds it.
    #[must_use]
    pub fn load_view(&self, ir: impl Fn(&str) -> Option<[u8; 32]>) -> Self {
        let functions = self
            .functions
            .iter()
            .enumerate()
            .filter_map(|(at, function)| {
                let digest = ir(&function.name)
                    .or_else(|| function.stub.as_ref().map(|stub| stub.ir))
                    .unwrap_or_default();
                self.stub(at, digest)
            })
            .collect();
        Self {
            functions,
            classes: self.classes.clone(),
            statics: self.statics.clone(),
            shape_codecs: self.shape_codecs.clone(),
            enums: self.enums.clone(),
            in_place: self.in_place,
            cheaper_forms: self.cheaper_forms,
            mutant_switch: self.mutant_switch,
            copies: self.copies.clone(),
            ..Self::default()
        }
    }

    /// The record of this program's load view ([`Self::load_view`]), with each span's file named
    /// by its index in `files`. `None` where a function is not a stub, a value has no stored
    /// form (a class reference resolved to a descriptor), a span names a file outside `files`,
    /// or the program was lowered with a switch the store does not key on.
    #[must_use]
    pub fn encode_load_view(&self, files: &[SourceId]) -> Option<Vec<u8>> {
        if !self.in_place || !self.cheaper_forms || self.mutant_switch {
            return None;
        }
        nvs_types::record::encode_with(&TypeInterner::default(), files, |w| {
            VIEW_FORMAT.put(w);
            self.functions.put(w);
            self.classes.put(w);
            self.statics.put(w);
            self.shape_codecs.put(w);
            self.enums.put(w);
            self.copies.put(w);
        })
    }

    /// The load view a record of [`Self::encode_load_view`] holds, with each span's file given
    /// the id in `files`. `None` where the record does not decode whole.
    #[must_use]
    pub fn decode_load_view(bytes: &[u8], files: &[SourceId]) -> Option<Self> {
        nvs_types::record::decode_with(bytes, &mut TypeInterner::default(), files, |r| {
            (u32::take(r)? == VIEW_FORMAT).then_some(())?;
            Some(Self {
                functions: Codec::take(r)?,
                classes: Codec::take(r)?,
                statics: Codec::take(r)?,
                shape_codecs: Codec::take(r)?,
                enums: Codec::take(r)?,
                in_place: true,
                cheaper_forms: true,
                mutant_switch: false,
                copies: Codec::take(r)?,
                ..Self::default()
            })
        })
    }
}
