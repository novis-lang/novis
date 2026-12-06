//! The codec of a stub's types, so a file's lowered part is written to the store with no
//! process's ids in it and read by a new process (`crate::lower::reuse`).
//!
//! Each type is written by `nvs_types::record`'s codec and its format: a value field by field,
//! a span as its file's index in a list the caller gives. A struct or an enum whose every field
//! can be written uses the macros, whose pattern names every field, so a new field does not
//! compile until it is written.
//!
//! **What a stub never holds fails the encode.** A [`Function`] with blocks, debug tables, loop
//! or form candidates, or no stub is not written, and nor is a [`ParamChecks`] with pending
//! types. A [`Class`] with constants, attributes, JSON or row codecs or property defaults is not
//! written either: the classes a file's lowering makes have none of them. A file whose part has
//! one is a miss in the next process, and is lowered as now. Each such field is written by hand
//! below, so it too is named and cannot be forgotten.
//!
//! **A form row's id is read back from [`crate::forms::ROWS`].** An id not on that list fails
//! the decode.

use nvs_types::record::{Codec, Reader, Writer, codec_enum, codec_struct};

use crate::copies::{Fix, KeptCopy, Reason};
use crate::effects::{Own, Summary, Touches};
use crate::forms::Recorded;
use crate::ir::{Class, ConstantRecipes, Function, Linked, ParamChecks, SlotCheck, Stub};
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
});

codec_enum!(Touches {
    0 => Anything,
    1 => Slots(slots),
});

codec_struct!(Summary { reads, writes });
codec_struct!(Own { own, callees });

codec_enum!(Reason {
    0 => ReadAfterChange,
    1 => FailureAfterChange,
    2 => StillUsed,
    3 => SlotKept,
    4 => CalleeUnknown,
});

codec_struct!(Fix { moved, before });
codec_struct!(KeptCopy { span, reason, fix });

impl Codec for Recorded {
    fn put(&self, w: &mut Writer<'_>) {
        let Self {
            span,
            row,
            fast,
            info,
        } = self;
        span.put(w);
        row.to_owned().put(w);
        fast.put(w);
        info.put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let span = Codec::take(r)?;
        let id = String::take(r)?;
        let row = crate::forms::ROWS.iter().find(|row| row.id == id)?.id;
        let fast = Codec::take(r)?;
        let info = Codec::take(r)?;
        Some(Self {
            span,
            row,
            fast,
            info,
        })
    }
}

codec_struct!(Linked {
    copies,
    forms,
    form_reads,
    summary,
    lends,
});

codec_struct!(Stub {
    ir,
    query_sites,
    copy_sites,
    extension_classes,
    constant_arrays,
    effects,
    linked,
});

/// An empty list writes nothing, and a stub with a constant array fails the encode
/// ([`ConstantRecipes`]'s reason).
impl Codec for ConstantRecipes {
    fn put(&self, w: &mut Writer<'_>) {
        if !self.0.is_empty() {
            w.fail();
        }
    }
    fn take(_: &mut Reader<'_>) -> Option<Self> {
        Some(Self::default())
    }
}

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
            stub: Some(Codec::take(r)?),
        })
    }
}

/// A class's method row ([`crate::MethodEntry`]): its name, its label, two bits, and its
/// parameters' names and declared types.
type MethodRow = (String, String, bool, bool, Vec<String>, Vec<String>);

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
        if !constants.is_empty()
            || !attributes.is_empty()
            || !codec.is_empty()
            || !db_codec.is_empty()
            || !defaults.is_empty()
        {
            w.fail();
            return;
        }
        label.put(w);
        fields.put(w);
        field_reprs.put(w);
        secret_fields.put(w);
        secret_returns.put(w);
        public_fields.put(w);
        protected_fields.put(w);
        readonly_fields.put(w);
        lateinit_fields.put(w);
        field_types.put(w);
        field_classes.put(w);
        field_checks.put(w);
        conforms.put(w);
        methods.len().put(w);
        for method in methods {
            put_method(method, w);
        }
        hooks.put(w);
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
        let public_fields = Codec::take(r)?;
        let protected_fields = Codec::take(r)?;
        let readonly_fields = Codec::take(r)?;
        let lateinit_fields = Codec::take(r)?;
        let field_types = Codec::take(r)?;
        let field_classes = Codec::take(r)?;
        let field_checks = Codec::take(r)?;
        let conforms = Codec::take(r)?;
        let count = usize::take(r)?;
        let mut methods = Vec::new();
        for _ in 0..count {
            methods.push(take_method(r)?);
        }
        Some(Self {
            label,
            fields,
            field_reprs,
            secret_fields,
            secret_returns,
            public_fields,
            protected_fields,
            readonly_fields,
            lateinit_fields,
            constants: Vec::new(),
            attributes: Vec::new(),
            field_types,
            field_classes,
            field_checks,
            conforms,
            methods,
            hooks: Codec::take(r)?,
            codec: Vec::new(),
            db_codec: Vec::new(),
            defaults: Vec::new(),
            ctor_arity: Codec::take(r)?,
            is_callable: Codec::take(r)?,
            no_instances: Codec::take(r)?,
            parent: Codec::take(r)?,
        })
    }
}
