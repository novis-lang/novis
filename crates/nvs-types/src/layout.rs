//! Every declared class's **field slot order** and its flattened set of
//! supertypes — the second thing this crate publishes for `nvs-ir` to read
//! back, alongside [`crate::expr_table`].
//!
//! # Why it lives here and not in `nvs-ir`
//!
//! Exactly [`crate::expr_table`]'s reasoning, and no new one: a slot order has
//! to put an ancestor's properties before a subclass's own
//! (`nvs_runtime::object`'s layout rule), which needs the resolved
//! [`ClassGraph`] — and `nvs-ir` deliberately does not depend on `nvs-hir` at
//! all. So the *resolution* happens once, here, and `nvs-ir` copies the answer
//! into `nvs_ir::ir::Class` rather than re-deriving it.
//!
//! # What it is not
//!
//! Not a byte layout. This table says *which slot index* a field occupies and
//! nothing about how wide one is, because `nvs_runtime::object` makes every
//! slot the same width — see that module's own docs for the decision and its
//! cost. `nvs-codegen` turns a slot index into an offset through
//! `nvs_runtime::field_offset`, so the arithmetic exists in exactly one place.
//!
//! # Declaration order is the slot order
//!
//! A class's own properties occupy slots in the order they are written, after
//! every slot its ancestors already claimed. That makes a recompile of an
//! unchanged file reproduce the same layout — the same stability property
//! `nvs_ir::ids` needs for a probe id, for the same reason: an artifact cached
//! under `rule:packaging/an-artifact-is-one-immutable-content-addressed-file` must still describe the code it is paired with.
//!
//! A `static` property claims no slot: `rule:statements/static-is-a-member-modifier` makes it class storage, not
//! instance storage. A *hooked* property (`rule:classes/property-hooks`) does claim one, even
//! when nothing ever reads it — Novis has no virtual/backed split, and
//! [`crate::signatures::PropertyHooks`] owns that decision and what it
//! spends.
//!
//! A root class that implements `Revocable` claims one more slot, slot 0,
//! before its own properties (`rule:classes/revocable-objects`). It is named
//! [`nvs_runtime::revoke::HIDDEN_SLOT_NAME`], which no property can be, so no
//! lookup by a property's name finds it. Every subclass inherits it at the same
//! index, and `nvs-codegen` reads a first slot of that name as the class being
//! revocable, so the slot and the class's flag cannot disagree. A class that is
//! not revocable has no such slot.
//!
//! A class that a loaded `extend` block adds a stored property to claims the
//! added slot, [`nvs_runtime::ADDED_SLOT_NAME`], after its own properties
//! (`rule:classes/an-added-property-lives-in-one-hidden-slot`). Every subclass
//! inherits it at the same index, and `nvs_runtime::ClassTable::define` finds
//! it by its name. A class no block adds a stored property to has no such
//! slot, so it pays nothing.
//!
//! Two kinds of type have no entry at all, by decision rather than by
//! omission. An **enum** has none: `rule:enums/closed-integer-type` makes it a closed integer
//! value type, not an instance with fields. A **`Core` class** has none
//! either — it has no source declaration for this walk to read, and
//! `nvs-stdlib` owns those as native Rust rather than as field-slot objects.
//! So the table holds exactly the classes declared in the files walked, and a
//! lookup that misses is a class from one of those two families rather than a
//! class this pass failed to lay out.

use std::sync::Arc;

use nvs_diagnostics::SourceFile;
use nvs_hir::{ClassGraph, QName};
use nvs_syntax::ast::{ClassMemberKind, Modifier, NamespaceDecl, PropertyMember, Stmt, StmtKind};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::defaults::ConstArg;
use crate::span_text;

/// A namespace name's segments — the same one-liner [`crate::check`] and
/// [`crate::signatures`] each keep for themselves, kept here too rather than
/// exported: it is two lines, and hoisting it would only move the duplication.
use nvs_hir::qname_segments;

/// One row of [`ClassLayout::methods`]: `(method name, declaring class label,
/// is `public`, is `protected`, parameter names, parameter type spellings)`.
///
/// A name rather than the tuple written out at each of the four layers that
/// carry it — this crate, `nvs_ir::ir::Class`, `nvs-codegen`'s own roster and
/// the pattern each of them destructures it with — so the shape is stated once
/// and a layer cannot come to disagree with the one above it about which
/// element is which. The field's own doc is what every element means.
///
/// The strings and lists are shared: every class that inherits a method holds
/// the declaring class's name and the declaration's own lists, so a row costs
/// four refcount increments and no allocation. **Cost:** a refcount header per
/// declared method's name and each of its two lists, against a copy of each per
/// inheriting class.
pub type MethodEntry = (Arc<str>, Arc<str>, bool, bool, Arc<[String]>, Arc<[String]>);

/// One class's or interface's instance-field slot order and supertype set.
#[derive(Clone, Debug, Default)]
pub struct ClassLayout {
    /// Every field slot in index order — every ancestor's first, then this
    /// class's own in declaration order. `$`-sigil not included.
    pub fields: Vec<String>,
    /// Whether each field slot is readable from outside its class, in
    /// [`Self::fields`]' own order — the property half of what
    /// [`Self::methods`]' third element says about a method.
    ///
    /// Carried for [`Self::methods`]' reason exactly: visibility is a keyword
    /// on a declaration and nothing below the front end can see one, while
    /// `rule:security/reflection-enforces-visibility`
    /// 's rule — a reflective read faces the check ordinary code at that
    /// site faces — has to be answered at run time, of a value whose class the
    /// checker never saw. `nvs_ir::ir::Class::public_fields` carries it down and
    /// `nvs_runtime::ClassDesc::field_is_public` is what
    /// `nvs_stdlib::reflect`'s walk asks.
    ///
    /// **Cost:** one `bool` per field slot per class, once per compiled unit.
    pub public_fields: Vec<bool>,
    /// Whether each field slot is declared `protected`, in [`Self::fields`]'
    /// own order and beside [`Self::public_fields`] rather than folded into
    /// it: two bits spell the three levels, and it is the *level* rather than
    /// the readable/not pair that
    /// `rule:security/reflection-enforces-visibility`
    /// needs. A `private` slot is the one both bits are false for, and it is
    /// reached only from the declaring class's own bodies, where a `protected`
    /// one is reached from every class in the hierarchy that declares it too —
    /// which is what an ordinary member access at each of those sites does.
    ///
    /// `nvs_ir::ir::Class::protected_fields` carries it down,
    /// `nvs_runtime::ClassDesc::field_is_protected` answers it and
    /// `nvs_runtime::visibility` is what asks.
    ///
    /// **Cost:** one `bool` per field slot per class, once per compiled unit.
    pub protected_fields: Vec<bool>,
    /// Whether each field slot is declared `readonly`, in [`Self::fields`]'
    /// own order. The checker refuses every `readonly` write it can see
    /// (`crate::ctor_init`), but a write through an erased receiver or through
    /// `Core\Reflect\ClassInfo::set` names no class it could check against.
    /// That write is checked where it lands, against this bit.
    ///
    /// `nvs_ir::ir::Class::readonly_fields` carries it down and
    /// `nvs_runtime::ClassDesc::field_is_readonly` answers it.
    ///
    /// **Cost:** one `bool` per field slot per class, once per compiled unit.
    pub readonly_fields: Vec<bool>,
    /// Each field slot's declared type as the declaration spells it, in
    /// [`Self::fields`]' own order, and the **empty string** for a slot no
    /// declaration laid out — the exception tree's, whose types live as
    /// `TypeId`s in [`crate::error_lib`] and never as text.
    ///
    /// A name rather than a [`crate::ty::TypeId`], because the reader is
    /// `Core\Reflect\PropertyInfo` and a descriptor is what it reads from: the
    /// interner that resolves an id is gone by then, and `nvs_runtime::Tag` —
    /// the one type fact the runtime already carries per slot — cannot tell
    /// `?int` from `int`, `array<string>` from `array<User>`, or one class from
    /// another. Carried for [`Self::public_fields`]' reason exactly, one step
    /// further: the spelling exists only where the declaration does.
    ///
    /// **Cost:** one `String` per field slot per class, once per compiled unit,
    /// never per request.
    pub field_types: Vec<String>,
    /// Every *other* class and interface an instance of this one also is,
    /// rendered the same way [`ClassLayout`]'s own key is. Transitive, and
    /// deliberately excluding the class itself — an `is` test checks identity
    /// separately (`nvs_runtime::ClassDesc::conforms_to`).
    pub conforms: Vec<String>,
    /// Every method callable on an instance of this class, as a
    /// [`MethodEntry`] — its own first,
    /// then the nearest ancestor declaring each name it does not. Only methods
    /// with a *body*: an abstract or bodiless interface method has no code to
    /// name.
    ///
    /// This is what `nvs_runtime::ClassDesc::method` answers a
    /// `static::method(...)` dispatch from, so the precedence has to be the
    /// language's: a class's own override, then its superclass chain, then an
    /// interface default (`rule:classes/interface-default-methods`). A depth-first walk that takes
    /// `extends` before `implements` produces exactly that order.
    ///
    /// The visibility bits are carried because the keyword has no source below
    /// the front end and one dispatch needs the level: a call whose receiver
    /// names no class is checked where it lands rather than where it was
    /// written, so `nvs_runtime::MethodRow` — the far end of this table — is
    /// what `nvs_runtime::visibility` reads that level off. Two bits rather
    /// than one three-valued field, for [`Self::protected_fields`]' reason
    /// exactly, and `private` is the pair both are false for. Every visibility
    /// question a receiver whose class is written down asks is answered at the
    /// call site instead, against the signature table.
    ///
    /// The parameter names ride with the row for that bit's reason one step
    /// further, and they are [`Self::field_types`]' reason exactly: a
    /// parameter's spelling exists only where its declaration does, and
    /// `nvs_runtime::MethodRow::arity` — the one other parameter fact the
    /// runtime carries — counts them without naming one. The `$` sigil is not
    /// included and the receiver is excluded, so the list is either that
    /// arity long or **empty**, which reads as "no declaration was read for
    /// this row" rather than "the method takes nothing": a synthesized
    /// exception constructor and a `rule:classes/delegation-by-property` forward
    /// are the two such rows, and neither has written parameters to spell.
    /// `Core\Reflect\MethodInfo::parameters` is what reads them back.
    ///
    /// The type spellings ride beside the names, in the same order and in
    /// [`Self::field_types`]' currency exactly: the text the declaration wrote
    /// with its whitespace collapsed, and the **empty string** for a parameter
    /// that wrote no type, which on a method is source
    /// `nvs_syntax::check_declarations` has already refused — only an anonymous
    /// function may leave one out, and an anonymous function declares no class member. The
    /// list is the names' own length or empty, and
    /// empty reads there exactly as it reads for the names, which is why the
    /// two travel as one row rather than as a pair a reader would have to check
    /// for agreement. `Core\Command`'s help page is what asks for them: a
    /// `nvs_runtime::Tag` nibble cannot tell `int` from `uint` and cannot name
    /// an enum, so a page rendering `[--retries]` has no other source for the
    /// word `uint`.
    ///
    /// **Cost:** two `String`s per declared parameter per method per class,
    /// once per compiled unit, never per request.
    pub methods: Vec<MethodEntry>,
    /// Every property hook an instance of this class answers, as `(property
    /// name, hook label, is the `set` accessor)` — its own first, then the
    /// nearest ancestor declaring each `(property, accessor)` pair it does
    /// not, on [`Self::methods`]' precedence exactly. Only hooks with a
    /// *body*: an abstract one is a requirement, not code.
    ///
    /// Beside the method roster rather than in it, because
    /// `rule:classes/property-hooks` makes a hook an accessor of a property
    /// and not a method: a `Class::name()` call must never reach one, and
    /// `Core\Reflect\ClassInfo::methods` reads [`Self::methods`].
    ///
    /// The label is `crate::signatures::hook_label`'s, which is the name the
    /// hook's compiled function is emitted under — the join
    /// `nvs-codegen` needs to put an address on the row, and the reason the
    /// declaring class is not carried separately as it is for a method.
    /// The accessor bit is carried rather than read back off the label's
    /// tail, so that spelling stays this crate's alone.
    pub hooks: Vec<(String, String, bool)>,
    /// Every class constant a program can name on this class — its own first,
    /// then the nearest ancestor declaring each name it does not, on
    /// [`Self::methods`]' precedence exactly.
    ///
    /// Flattened rather than own-only for the reason
    /// `rule:core-classes/reflect` gives the two rosters beside it: a roster
    /// that dropped an inherited name would answer a declared constant and a
    /// misspelling the same way, and `Foo::BAR` in source reads through the
    /// chain, so a description that did not would describe a different class
    /// than the one running.
    ///
    /// **Cost:** one [`ClassConstant`] per constant per class, once per
    /// compiled unit, never per request.
    pub constants: Vec<ClassConstant>,
    /// Every `#[...]` attached to this declaration or to one of its own
    /// members, in source order — the class first, then each member's in
    /// declaration order.
    ///
    /// **Own-only, where [`Self::constants`] beside it is flattened**, and the
    /// difference is the difference between the two things: a constant is a
    /// *name a program may write on this class*, which `Foo::BAR` resolves up
    /// the chain, while an attribute is a fact about *where it was written*.
    /// A roster that inherited one would report a base class's attach site as
    /// this class's, which is the one thing
    /// `rule:attributes/a-retrieval-matches-the-declaration-it-names`'s target spellings never do.
    ///
    /// **Cost:** one [`ClassAttribute`] per attach site per class, once per
    /// compiled unit, never per request.
    pub attributes: Vec<ClassAttribute>,
    /// Whether the class can have no instances: an `abstract` class or an
    /// interface, the compiler's own interfaces included. The exception tree's
    /// classes have instances.
    ///
    /// The answer is `nvs_hir::ClassLinks::concrete`'s, the one question `new`
    /// asks, carried down because a class named only at run time is made by
    /// `Core\Reflect\ClassInfo::construct` and decoded by `Core\Serialize`
    /// where no class graph exists. `nvs_ir::ir::Class::no_instances` carries
    /// it on and `nvs_runtime::ClassDesc::has_no_instances` answers it.
    ///
    /// **Cost:** one `bool` per class, once per compiled unit.
    pub no_instances: bool,
    /// The class this one extends, rendered as [`Self::conforms`] renders its
    /// names, or `None` for a class that extends none and for an interface.
    ///
    /// An interface's `extends` list names interfaces, possibly several, and
    /// none of them is a parent class, so an interface carries none. A class
    /// extending a `Core` class carries that name, because it is true.
    /// `Core\Reflect\ClassInfo::parent` reads it through
    /// `nvs_ir::ir::Class::parent` and `nvs_runtime::ClassDesc::parent`, since a
    /// class named only at run time has no class graph to ask.
    ///
    /// **Cost:** one `String` per class that extends one, once per compiled
    /// unit, never per request.
    pub parent: Option<String>,
}

/// One attached attribute, as much of it as a reflective description reads
/// back: which declaration it is written on, the name the named form gave it,
/// and its payload folded field by field.
///
/// A second reading of the same `#[...]` the checker's own
/// `crate::retrieval` walk indexes. That walk answers `Core\Attributes::get<T>`
/// and borrows the AST to do it. This roster is the other question:
/// `Core\Reflect\ClassInfo::attributes` names the attach sites of a class the
/// checker never saw, so what it needs is owned data on the descriptor. The
/// payload's values are the checker's, and [`Self::fields`] says how.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct ClassAttribute {
    /// The member the attribute is written on — the **empty string** for the
    /// class or interface declaration itself.
    ///
    /// A property's name with no `$` sigil, or a method's name; a parameter's
    /// attach site names the method here and the parameter in
    /// [`Self::parameter`], which is
    /// `rule:attributes/a-retrieval-matches-the-declaration-it-names`'s own pair of target spellings
    /// kept as a pair rather than folded into one invented one.
    pub member: String,
    /// The parameter of [`Self::member`] the attribute is written on, or the
    /// empty string for every other attach site.
    pub parameter: String,
    /// The name as it is written, `Index` or `Storable::Index`. `nvs-ir`
    /// replaces it with the full name of the declaration it resolves to
    /// ([`Self::name_span`]), which is what
    /// `Core\Reflect\AttributeInfo::name` returns
    /// (`rule:attributes/a-retrieval-matches-the-declaration-it-names`). This
    /// pass runs without the checker's answers, so it cannot resolve the name
    /// itself.
    pub name: String,
    /// The span of the name, the key the checker records the declaration it
    /// resolves to under (`nvs_types::ExprTypeTable::attribute_name_at`).
    pub name_span: Option<nvs_diagnostics::Span>,
    /// The span of the whole attribute, the key the checker records the
    /// folded payload under (`nvs_types::ExprTypeTable::reflected_value`).
    pub span: nvs_diagnostics::Span,
    /// The payload's fields in source order. This pass leaves each value
    /// `None`, and `nvs-ir` fills it from the payload the checker folded.
    ///
    /// The checker folds a payload with [`crate::defaults::fold_constant_value`]
    /// in the attach site's scope, the folder `Core\Attributes::get` uses
    /// (`rule:attributes/retrieval-folds-while-checking`). A payload value
    /// that is a class constant, an enum case or `Foo::class` resolves through
    /// that scope's namespace and `use` table, which this pass does not build.
    ///
    /// `None` is a value's absence and not a field's, on
    /// [`ClassConstant::value`]'s terms exactly — the field keeps its row, and
    /// `Core\Reflect\AttributeInfo::field` reports the bound rather than a name
    /// it does not know.
    ///
    /// No `secret` bit rides here, where [`ClassConstant::secret`] needs one: a
    /// `secret` class constant reaching a payload is refused where it is
    /// written (`E0727`, `rule:attributes/payload-is-a-compile-time-constant`),
    /// so no qualified value is ever in one to hand back.
    pub fields: Vec<(String, Option<ConstArg>)>,
}

/// One class constant, as much of it as a reflective description reads back:
/// the name, the two bits that spell its visibility, the one
/// `rule:security/secret-qualifier` bit, and the value itself.
///
/// A struct rather than [`ClassLayout::methods`]' tuple because the last field
/// is a value and not a spelling, and that is the decision this roster turns
/// on. A constant *is* its value — a reflective read that answered the
/// declaration's source text would hand back `"[1, 2]"` and `"1 + 1"` and make
/// every caller write a parser — so the value the checker folds in the
/// declaring class's scope (`crate::consts::record_reflected_value`) is what
/// travels, and `nvs_runtime::ConstantDesc` is where it lands.
///
/// **A `None` value is a value's absence, not a constant's.** A constant whose
/// right-hand side does not fold keeps its row — the name and the visibility
/// are as much a fact about the class as any other constant's — and only the
/// value is missing, which `Core\Reflect\ClassInfo::constant` reports as the
/// bound it is rather than as a name it does not know.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct ClassConstant {
    /// The constant's name, as its declaration writes it — no class qualifier
    /// and no `::`.
    pub name: String,
    /// Whether code outside the declaring class may name it, on
    /// [`ClassLayout::public_fields`]' terms.
    pub public: bool,
    /// Whether it is declared `protected` — the second bit, read for
    /// [`ClassLayout::protected_fields`]' reason exactly, so a subclass's site
    /// reaches what an ordinary `static::CONST` there reaches.
    pub protected: bool,
    /// Whether the declaration's own annotation carries
    /// `rule:security/secret-qualifier`'s `secret`.
    ///
    /// It travels because the reflective read's return type is `mixed`, which
    /// carries no qualifier: a `secret string` handed back through one would be
    /// an ordinary string at the next sink, and
    /// `rule:security/secret-sinks-refuse`'s refusal would never be made. So
    /// the bit rides with the value and the reading member refuses rather than
    /// laundering — security under `rule:programs/memory-priority`, bought with
    /// one `bool`.
    pub secret: bool,
    /// The span of the declaration's name, the key the checker records the
    /// folded value under (`nvs_types::ExprTypeTable::reflected_value`).
    /// `None` for a constant the compiler made, whose [`Self::value`] is
    /// already set.
    pub name_span: Option<nvs_diagnostics::Span>,
    /// The declaration's value. This pass leaves it `None` for a declared
    /// constant, and `nvs-ir` fills it from the value the checker folded.
    pub value: Option<ConstArg>,
}

crate::record::codec_struct!(ClassAttribute {
    member,
    parameter,
    name,
    name_span,
    span,
    fields,
});
crate::record::codec_struct!(ClassConstant {
    name,
    public,
    protected,
    secret,
    name_span,
    value,
});

impl ClassLayout {
    /// The slot `field` occupies, if this class has one for it.
    #[must_use]
    pub fn slot_of(&self, field: &str) -> Option<usize> {
        self.fields.iter().position(|name| name == field)
    }
}

/// Every declared class's [`ClassLayout`], keyed by its rendered `Class`/
/// `Ns\Class` label — the same rendering
/// [`crate::expr_table::ExprTypeTable::method_label`] uses for a method
/// label's class half, so `nvs-ir` can match a `New`/`FieldGet` target against
/// it without re-spelling a namespace.
#[derive(Debug, Default)]
pub struct ClassLayoutTable {
    /// Each layout is shared, so a table [`KeptLayouts`] builds again takes
    /// each unchanged class's layout by a refcount.
    by_label: FxHashMap<Arc<str>, Arc<ClassLayout>>,
}

impl ClassLayoutTable {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// One class's layout, if it was declared in the files this table was
    /// built from.
    #[must_use]
    pub fn get(&self, label: &str) -> Option<&ClassLayout> {
        self.by_label.get(label).map(Arc::as_ref)
    }

    /// Every class, label and layout, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &ClassLayout)> {
        self.by_label
            .iter()
            .map(|(label, layout)| (label.as_ref(), layout.as_ref()))
    }

    /// How many classes have a layout.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_label.len()
    }

    /// Whether nothing was collected.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_label.is_empty()
    }
}

/// What one declaration says about one of its own methods: `(method name, is
/// `public`, is `protected`, parameter names, parameter type spellings)` — a
/// [`MethodEntry`] without the declaring class label, which is the one element
/// the declaration itself does not spell and [`flatten_methods`] joins on.
type OwnMethod = (Arc<str>, bool, bool, Arc<[String]>, Arc<[String]>);

/// What one declaration says about one of its own instance properties:
/// `(property name, is `public`, is `protected`, is `readonly`, declared type
/// spelling)` — [`own_properties`]' row, which [`flatten_fields`] walks a
/// chain of into [`ClassLayout::fields`] and the bit lists beside it.
type OwnField = (String, bool, bool, bool, String);

/// What every declaration says about its own methods, keyed by the class that
/// wrote them — [`own_methods`]' answer before [`flatten_methods`] walks a
/// chain of them into [`ClassLayout::methods`].
type OwnMethods = FxHashMap<QName, Vec<OwnMethod>>;

/// Builds the layout of every class and interface declared in any file of
/// `files`, plus the two rosters no source declares — `nvs_hir::errors`'
/// exception tree and `nvs_hir::interfaces`' global interfaces.
///
/// `graph` is the already-resolved hierarchy `nvs_hir::resolve_file` or
/// `nvs_hir::resolve_program` produced for the same set of files — the one
/// thing this pass cannot derive from the AST, since an `extends Foo`
/// reference has to be resolved against the active namespace and imports.
/// The set is walked whole before any layout is assembled: a subclass in one
/// file inherits the slots of a base declared in another, and a per-file
/// table would place its own properties at slot zero.
///
/// A class whose ancestor chain is broken (an unresolved or cyclic `extends`,
/// both of which `nvs_hir::hierarchy` has already diagnosed) simply gets a
/// layout built from as much of the chain as resolves, rather than being
/// omitted: this pass never reports a diagnostic of its own, so leaving a hole
/// would turn an already-reported error into a second, unexplained failure
/// further down the pipeline.
#[must_use]
pub fn build_class_layouts(
    files: &[crate::ProgramFile<'_>],
    graph: &ClassGraph,
) -> ClassLayoutTable {
    let mut rosters = Rosters::base();
    for file in files {
        collect_own(file.stmts, file.src, &[], &mut rosters.own());
    }
    let added = rosters.added(graph);
    let reserved = reserved();
    // Each class is laid out once, so its attribute list moves into its layout.
    let mut attributes = std::mem::take(&mut rosters.attributes);
    let mut table = ClassLayoutTable::default();
    // One layout per class below, so the map takes its room once.
    table.by_label.reserve(rosters.properties.len());
    let mut scratch = Scratch::default();
    for qname in rosters.properties.keys() {
        let own_attributes = attributes.remove(qname).unwrap_or_default();
        let layout = scratch.layout_of(qname, graph, &rosters, &added, &reserved, own_attributes);
        table
            .by_label
            .insert(Arc::from(qname.as_str()), Arc::new(layout));
    }
    table
}

/// Every declaration's own rosters, keyed by the class that wrote them: what
/// [`collect_own`] finds in a set of files, before a flattening walk reads a
/// chain of them. A program's whole set is [`Rosters::base`] with each file's
/// added, and [`KeptLayouts`] keeps one per file.
#[derive(Debug, Default, PartialEq)]
struct Rosters {
    properties: FxHashMap<QName, Vec<OwnField>>,
    methods: OwnMethods,
    hooks: FxHashMap<QName, Vec<(String, String, bool)>>,
    constants: FxHashMap<QName, Vec<ClassConstant>>,
    attributes: FxHashMap<QName, Vec<ClassAttribute>>,
    interfaces: FxHashSet<QName>,
    storing_blocks: FxHashSet<QName>,
}

impl Rosters {
    /// The rosters [`collect_own`] fills, as one parameter.
    fn own(&mut self) -> Own<'_> {
        Own {
            properties: &mut self.properties,
            methods: &mut self.methods,
            hooks: &mut self.hooks,
            constants: &mut self.constants,
            attributes: &mut self.attributes,
            interfaces: &mut self.interfaces,
            storing_blocks: &mut self.storing_blocks,
        }
    }

    /// One file's own rosters.
    fn of_file(file: &crate::ProgramFile<'_>) -> Self {
        let mut part = Self::default();
        collect_own(file.stmts, file.src, &[], &mut part.own());
        part
    }

    /// Every class, interface and block these rosters name.
    fn names(&self) -> impl Iterator<Item = &QName> {
        self.properties
            .keys()
            .chain(self.methods.keys())
            .chain(self.interfaces.iter())
            .chain(self.storing_blocks.iter())
    }

    /// Adds a copy of each of `part`'s rows.
    fn absorb(&mut self, part: &Self) {
        fn copy<V: Clone>(into: &mut FxHashMap<QName, V>, from: &FxHashMap<QName, V>) {
            into.extend(from.iter().map(|(name, rows)| (name.clone(), rows.clone())));
        }
        copy(&mut self.properties, &part.properties);
        copy(&mut self.methods, &part.methods);
        copy(&mut self.hooks, &part.hooks);
        copy(&mut self.constants, &part.constants);
        copy(&mut self.attributes, &part.attributes);
        self.interfaces.extend(part.interfaces.iter().cloned());
        self.storing_blocks
            .extend(part.storing_blocks.iter().cloned());
    }

    /// Takes out each of `part`'s rows.
    fn remove(&mut self, part: &Self) {
        for name in part.names() {
            self.properties.remove(name);
            self.methods.remove(name);
            self.hooks.remove(name);
            self.constants.remove(name);
            self.attributes.remove(name);
            self.interfaces.remove(name);
            self.storing_blocks.remove(name);
        }
    }

    /// Each class a loaded block adds a stored property to, which takes the
    /// added slot (`rule:classes/an-added-property-lives-in-one-hidden-slot`).
    /// A block whose target did not resolve was already reported, and gives
    /// nothing.
    fn added(&self, graph: &ClassGraph) -> FxHashSet<QName> {
        self.storing_blocks
            .iter()
            .filter_map(|block| graph.block_target(block))
            .filter(|target| {
                self.properties.contains_key(*target) && !self.interfaces.contains(*target)
            })
            .cloned()
            .collect()
    }

    /// The two rosters no source declares: `nvs_hir::errors`' exception tree
    /// and `nvs_hir::interfaces`' global interfaces.
    fn base() -> Self {
        let mut own = Self::default();
        // The exception tree first: it has no source declaration to collect from
        // (`nvs_hir::errors`), and a user class extending it needs its four slots
        // already claimed before its own are appended.
        for (name, _) in nvs_hir::errors::TREE {
            // Public on `own_methods`' terms, and for its reason: `Throwable`'s four
            // properties are read from inside every `catch` block, and a
            // synthesized declaration writes no modifier to read. Readonly, because
            // the synthesized constructor writes each slot inline and nothing writes
            // it after (`rule:classes/readonly-is-written-once`), so a write through
            // an erased receiver throws. The declared type is
            // `ClassLayout::field_types`' empty case for the reason that field's doc
            // gives: this roster is names, and `crate::error_lib` types it in a
            // currency no text of these slots exists in.
            let fields = nvs_hir::errors::own_properties(name)
                .iter()
                .map(|p| ((*p).to_owned(), true, false, true, String::new()))
                .collect();
            // These constructors are synthesized rather than written
            // (`nvs_ir::lower::exception`), so they are the methods with a body
            // that no source walk can find. One per class that declares
            // properties of its own — `nvs_hir::errors::declares_constructor`.
            let methods = if nvs_hir::errors::declares_constructor(name) {
                // Public: the `Core\Error` tree is constructed by every program that
                // throws, and a synthesized member writes no modifier — see
                // `own_methods` on why absent reads as `public`. Neither parameter
                // roster is filled, which is `ClassLayout::methods`' empty case:
                // `crate::error_lib` seeds this constructor in the call site's
                // currency — a message and an options bag — while the lowered body
                // takes the flattened values, so no one declaration spells its
                // parameters or types them.
                vec![(
                    Arc::from("constructor"),
                    true,
                    false,
                    Arc::from([]),
                    Arc::from([]),
                )]
            } else {
                Vec::new()
            };
            own.properties.insert(QName::parse(name), fields);
            own.methods.insert(QName::parse(name), methods);
        }
        // The compiler-declared global interfaces, for the same reason and on the
        // same terms (`nvs_hir::interfaces`): nothing declares `Stringable` in
        // source, but `$x is Stringable` needs a descriptor to point at
        // and `class S implements Stringable` needs the edge to it in `conforms`,
        // which `collect_conforms` only keeps for a label the table has an entry
        // for. Both lists are empty: an interface declares no property, and no
        // member on the roster has code for a descriptor's method table to name —
        // every one but `Parses::tryParse` is bodiless (`crate::iter_lib`), and
        // that default is a signature the checker resolves against rather than a
        // compiled function, so a class inheriting it inherits nothing to enter
        // here.
        for (name, _) in nvs_hir::interfaces::RESERVED {
            own.properties.insert(QName::parse(name), Vec::new());
            own.methods.insert(QName::parse(name), Vec::new());
        }
        own
    }
}

/// The names of `nvs_hir::interfaces`' global interfaces, which no source declares.
fn reserved() -> Vec<QName> {
    nvs_hir::interfaces::RESERVED
        .iter()
        .map(|(name, _)| QName::parse(name))
        .collect()
}

/// What every class's walk fills, emptied before each. One pair of sets and one
/// list of each kind serve every class, and each layout keeps exact lists of
/// its own, built from them.
#[derive(Default)]
struct Scratch<'a> {
    seen: Seen<'a>,
    slots: Vec<OwnField>,
    conforms: Vec<&'a QName>,
}

impl<'a> Scratch<'a> {
    /// The layout of `qname`, flattened from `rosters` along `graph`, with
    /// `attributes` as its own. One [`nvs_diagnostics::work::Kind::Layouts`].
    fn layout_of(
        &mut self,
        qname: &'a QName,
        graph: &'a ClassGraph,
        rosters: &'a Rosters,
        added: &FxHashSet<QName>,
        reserved: &[QName],
        attributes: Vec<ClassAttribute>,
    ) -> ClassLayout {
        nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Layouts);
        let Self {
            seen,
            slots,
            conforms,
        } = self;
        let interfaces = &rosters.interfaces;
        slots.clear();
        flatten_fields(
            qname,
            graph,
            &rosters.properties,
            added,
            slots,
            seen.cleared(),
        );
        let mut fields = Vec::with_capacity(slots.len());
        let mut public_fields = Vec::with_capacity(slots.len());
        let mut protected_fields = Vec::with_capacity(slots.len());
        let mut readonly_fields = Vec::with_capacity(slots.len());
        let mut field_types = Vec::with_capacity(slots.len());
        for (name, public, protected, readonly, ty) in slots.drain(..) {
            fields.push(name);
            public_fields.push(public);
            protected_fields.push(protected);
            readonly_fields.push(readonly);
            field_types.push(ty);
        }

        conforms.clear();
        let entered = &mut seen.cleared().classes;
        entered.insert(qname);
        collect_conforms(qname, graph, conforms, entered);

        let mut methods = Vec::new();
        flatten_methods(qname, graph, &rosters.methods, &mut methods, seen.cleared());

        let mut hooks = Vec::new();
        flatten_hooks(qname, graph, &rosters.hooks, &mut hooks, seen.cleared());

        let mut constants = Vec::new();
        flatten_constants(
            qname,
            graph,
            &rosters.constants,
            &mut constants,
            seen.cleared(),
        );

        ClassLayout {
            fields,
            public_fields,
            protected_fields,
            readonly_fields,
            field_types,
            conforms: conforms.iter().map(ToString::to_string).collect(),
            methods,
            hooks,
            constants,
            // Own-only, so there is no flattening walk beside the three
            // above — `ClassLayout::attributes` owns why.
            attributes,
            // A compiler-declared interface has no link record that says
            // so, and every other class has the one `new` reads.
            no_instances: reserved.contains(qname)
                || graph.get(qname).is_some_and(|links| !links.concrete),
            // A class has at most one `extends` entry, and an interface's
            // entries are interfaces, so only a class's first one is a parent.
            parent: if reserved.contains(qname) || interfaces.contains(qname) {
                None
            } else {
                graph
                    .get(qname)
                    .and_then(|links| links.extends.first())
                    .map(QName::to_string)
            },
        }
    }
}

/// A program's class layouts, kept between its compiles under `[opcache]
/// incremental` and built again per changed file.
///
/// Each file's own rosters are kept under its id and text hash, so a file
/// whose text did not move is not walked again. A file whose text moved is
/// walked, and when its rosters are what they were, its classes keep their
/// layouts: a body edit builds no layout. A class is laid out again when its
/// own rosters or those of a class it extends or implements moved. Every class
/// is laid out again when the class graph or the set of classes an `extend`
/// block adds a slot to moved, since either can move any class's chain.
///
/// **What it spends:** per program, one copy of each file's rosters and of
/// the program's merged rosters, one copy of the class graph, and the table,
/// which the compile builds anyway. All of it is replaced by the next compile
/// and freed with the session that keeps it.
#[derive(Debug, Default)]
pub struct KeptLayouts {
    /// Each file's own rosters, by its id, with the text hash they were read from.
    parts: FxHashMap<nvs_diagnostics::SourceId, ([u8; 32], Rosters)>,
    /// [`Rosters::base`] with every file's part added.
    rosters: Rosters,
    /// The graph the table was built over.
    graph: ClassGraph,
    /// The classes that take the added slot, as the table has them.
    added: FxHashSet<QName>,
    /// The last table, `None` before the first build.
    table: Option<Arc<ClassLayoutTable>>,
}

impl KeptLayouts {
    /// [`build_class_layouts`] of `files` over `graph`, laying out only the
    /// classes whose rosters or chain moved since the last call.
    pub fn build(
        &mut self,
        files: &[crate::ProgramFile<'_>],
        graph: &ClassGraph,
    ) -> Arc<ClassLayoutTable> {
        let first = self.table.is_none();
        if first {
            self.rosters = Rosters::base();
            self.parts.clear();
        }
        let mut parts = FxHashMap::default();
        parts.reserve(files.len());
        let mut gone = Vec::new();
        let mut fresh = Vec::new();
        for file in files {
            let id = file.src.id();
            let hash = file.src.text_hash();
            match self.parts.remove(&id) {
                Some((kept, part)) if kept == hash => {
                    parts.insert(id, (hash, part));
                }
                old => {
                    let part = Rosters::of_file(file);
                    match old {
                        Some((_, old)) if old == part => {}
                        Some((_, old)) => {
                            gone.push(old);
                            fresh.push(id);
                        }
                        None => fresh.push(id),
                    }
                    parts.insert(id, (hash, part));
                }
            }
        }
        // A file this program no longer loads.
        gone.extend(self.parts.drain().map(|(_, (_, part))| part));
        self.parts = parts;
        // Every old row goes before any new one comes, so a class that moved
        // from one file to another keeps the new file's rows.
        let mut changed: FxHashSet<QName> = FxHashSet::default();
        for part in &gone {
            self.rosters.remove(part);
            changed.extend(part.names().cloned());
        }
        for id in &fresh {
            let part = &self.parts[id].1;
            self.rosters.absorb(part);
            changed.extend(part.names().cloned());
        }
        let added = self.rosters.added(graph);
        let every = first || self.graph != *graph || self.added != added;
        if let Some(table) = &self.table
            && !every
            && changed.is_empty()
        {
            return Arc::clone(table);
        }
        let old = self.table.take();
        let changed: FxHashSet<&str> = changed.iter().map(QName::as_str).collect();
        let reserved = reserved();
        let mut table = ClassLayoutTable::default();
        table.by_label.reserve(self.rosters.properties.len());
        let mut scratch = Scratch::default();
        for qname in self.rosters.properties.keys() {
            let kept = old
                .as_deref()
                .and_then(|old| old.by_label.get_key_value(qname.as_str()));
            if let Some((label, layout)) = kept
                && !every
                && !changed.contains(qname.as_str())
                && !layout
                    .conforms
                    .iter()
                    .any(|above| changed.contains(above.as_str()))
            {
                table.by_label.insert(Arc::clone(label), Arc::clone(layout));
                continue;
            }
            let attributes = self
                .rosters
                .attributes
                .get(qname)
                .cloned()
                .unwrap_or_default();
            let layout =
                scratch.layout_of(qname, graph, &self.rosters, &added, &reserved, attributes);
            table
                .by_label
                .insert(Arc::from(qname.as_str()), Arc::new(layout));
        }
        if every {
            self.graph = graph.clone();
        }
        self.added = added;
        let table = Arc::new(table);
        self.table = Some(Arc::clone(&table));
        table
    }
}

/// The rosters [`collect_own`] fills as it descends, gathered into one
/// parameter because one walk is what fills all of them: a map apiece would be
/// five walks over the same statements, each re-deriving the namespace the
/// others already resolved.
struct Own<'r> {
    properties: &'r mut FxHashMap<QName, Vec<OwnField>>,
    methods: &'r mut OwnMethods,
    hooks: &'r mut FxHashMap<QName, Vec<(String, String, bool)>>,
    constants: &'r mut FxHashMap<QName, Vec<ClassConstant>>,
    attributes: &'r mut FxHashMap<QName, Vec<ClassAttribute>>,
    /// Every declared interface, which [`ClassLayout::parent`] reads: the
    /// class graph's links do not say which kind a declaration is.
    interfaces: &'r mut FxHashSet<QName>,
    /// Every `extend` block that adds a stored property, by the block's name.
    /// Its target takes the added slot ([`flatten_fields`]).
    storing_blocks: &'r mut FxHashSet<QName>,
}

/// Records each declared class's/interface's *own* instance properties, in
/// declaration order.
fn collect_own(stmts: &[Stmt], src: &SourceFile, namespace: &[String], out: &mut Own<'_>) {
    let mut current = namespace.to_vec();
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::NamespaceDecl(NamespaceDecl { name, body, .. }) => {
                let scoped = name
                    .as_ref()
                    .map_or_else(Vec::new, |n| qname_segments(src, n));
                match body {
                    Some(block) => {
                        collect_own(&block.stmts, src, &scoped, out);
                    }
                    None => current = scoped,
                }
            }
            StmtKind::ClassDecl(decl) => {
                let qname = QName::join(&current, span_text(src, decl.name.span));
                out.properties
                    .insert(qname.clone(), own_properties(&decl.members, src));
                out.methods
                    .insert(qname.clone(), own_methods(&decl.members, src));
                out.hooks
                    .insert(qname.clone(), own_hooks(&qname, &decl.members, src));
                out.constants
                    .insert(qname.clone(), own_constants(&decl.members, src));
                out.attributes.insert(
                    qname.clone(),
                    own_attributes(&decl.attributes, &decl.members, src),
                );
            }
            // An interface declares no instance property (`rule:classes/interface-default-methods` gives
            // it method bodies, not state), but it still needs an entry: it is
            // a legal `is` target and a legal `catch` type, so
            // `nvs-codegen` must have a descriptor to point at. Its *default*
            // method bodies are real code, though, so they are collected the
            // same way a class's are.
            StmtKind::InterfaceDecl(decl) => {
                let qname = QName::join(&current, span_text(src, decl.name.span));
                out.properties.insert(qname.clone(), Vec::new());
                out.methods
                    .insert(qname.clone(), own_methods(&decl.members, src));
                // An interface declares no *hooked* property either, its
                // properties being none at all; the entry is still made, on
                // the terms above.
                out.hooks
                    .insert(qname.clone(), own_hooks(&qname, &decl.members, src));
                // Constants are the one roster an interface fills as a class
                // does: `interface Limits { const int MAX = 10; }` is a name
                // every implementor answers, so the walk reads the same
                // members here that it reads there.
                out.constants
                    .insert(qname.clone(), own_constants(&decl.members, src));
                // Attributes likewise: `rule:attributes/attach-sites-and-forms`
                // names an interface and its members among the sites, and an
                // interface is a declaration a reflective description reaches
                // through `forClass` like any other.
                out.attributes.insert(
                    qname.clone(),
                    own_attributes(&decl.attributes, &decl.members, src),
                );
                out.interfaces.insert(qname);
            }
            // A block declares no slot of its own. One that adds a stored
            // property gives its target the added slot, which
            // `build_class_layouts` reads once every file is walked.
            StmtKind::ExtendDecl(decl) => {
                let stores = decl.members.iter().any(|member| {
                    matches!(&member.kind, ClassMemberKind::Property(p)
                        if crate::extend::is_stored_added(p))
                });
                if stores {
                    out.storing_blocks
                        .insert(QName::join(&current, span_text(src, decl.name.span)));
                }
            }
            _ => {}
        }
    }
}

/// One declaration's own method names, each with the two bits that spell its
/// visibility and the name and declared type of every parameter it writes —
/// only those with a body, since a bodiless one has no compiled code for a
/// descriptor to point at.
///
/// The parameters are read here for [`own_properties`]' reason: both spellings
/// are a keyword's neighbour and live exactly as long, and [`declared_type`] is
/// the one that renders the type, so a parameter and a property report their
/// declarations in one currency. A promoted one is a
/// parameter like any other and keeps its place in both lists, where
/// [`own_properties`] also claims a slot for it, and the receiver is not among
/// them — `nvs_runtime::MethodRow::arity`, which this list is read against,
/// counts what the source wrote.
///
/// A declaration that wrote no visibility keyword at all counts as `public`,
/// which is `nvs_syntax::check_declarations`' `E_MISSING_VISIBILITY` already
/// being reported for it: this pass only has to not invent a level for source
/// that is being refused anyway, and the same reading is what keeps a
/// synthesized method — an exception constructor, `rule:iteration/generators`'s state machine
/// — callable, none of them writing a modifier.
fn own_methods(members: &[nvs_syntax::ast::ClassMember], src: &SourceFile) -> Vec<OwnMethod> {
    members
        .iter()
        .filter_map(|member| match &member.kind {
            // A method with no parameters shares the empty lists.
            ClassMemberKind::Method(m) if m.body.is_some() => Some((
                Arc::from(span_text(src, m.name)),
                is_public(&m.modifiers),
                is_protected(&m.modifiers),
                if m.params.is_empty() {
                    Arc::default()
                } else {
                    m.params
                        .iter()
                        .map(|p| crate::strip_sigil(span_text(src, p.name)).to_owned())
                        .collect::<Arc<[String]>>()
                },
                if m.params.is_empty() {
                    Arc::default()
                } else {
                    m.params
                        .iter()
                        .map(|p| declared_type(src, p.ty.as_ref()))
                        .collect::<Arc<[String]>>()
                },
            )),
            _ => None,
        })
        .collect()
}

/// One declaration's own property hooks, as `(property name, hook label, is
/// the `set` accessor)` — only those with a body, on [`own_methods`]' terms
/// exactly, since an abstract hook states a requirement and compiles to
/// nothing.
///
/// The label is spelled here with [`crate::signatures::hook_label`] rather
/// than assembled downstream, which is that function's whole purpose: the
/// hook's *definition* and every name for it agree by construction. `class` is
/// the declaration's own qualified name, so an inherited hook still carries
/// the class whose body it is — the join `nvs-codegen` makes to find its
/// compiled address.
fn own_hooks(
    class: &QName,
    members: &[nvs_syntax::ast::ClassMember],
    src: &SourceFile,
) -> Vec<(String, String, bool)> {
    members
        .iter()
        .filter_map(|member| match &member.kind {
            ClassMemberKind::Property(p) => p.hooks.as_ref().map(|hooks| (p, hooks)),
            _ => None,
        })
        .flat_map(|(p, hooks)| {
            let name = crate::strip_sigil(span_text(src, p.name)).to_owned();
            hooks
                .iter()
                .filter(|hook| hook.body.is_some())
                .map(|hook| {
                    (
                        name.clone(),
                        crate::signatures::hook_label(class, &name, hook.kind),
                        hook.kind == nvs_syntax::ast::PropertyHookKind::Set,
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// One declaration's own class constants, each with the span its folded value
/// is recorded under ([`ClassConstant::name_span`]).
///
/// Every one of them, where [`own_methods`] keeps only what has a body: a
/// constant is a declaration and nothing else, so there is no bodiless half to
/// exclude. The `secret` bit is [`crate::consts::type_carries_secret`]'s,
/// reused rather than rewritten.
fn own_constants(members: &[nvs_syntax::ast::ClassMember], src: &SourceFile) -> Vec<ClassConstant> {
    members
        .iter()
        .filter_map(|member| match &member.kind {
            ClassMemberKind::Const(c) => Some(ClassConstant {
                name: span_text(src, c.name).to_owned(),
                public: is_public(&c.modifiers),
                protected: is_protected(&c.modifiers),
                secret: c
                    .ty
                    .as_ref()
                    .is_some_and(crate::consts::type_carries_secret),
                name_span: Some(c.name),
                value: None,
            }),
            _ => None,
        })
        .collect()
}

/// One declaration's own attach sites, in source order: the declaration's own
/// `#[...]` groups first, then each member's, and each method's parameters'
/// after that method's own.
///
/// The site walk `crate::retrieval` makes over the same members,
/// made a second time and for the other reader: that one indexes an attach site
/// by the target a `Core\Attributes::get` call names and borrows the AST to do
/// it, where this one owns what it reads because it is headed for a class
/// descriptor that outlives every source file. The two agree on *which* sites
/// exist because they read the same member kinds — a class's or interface's
/// own groups, a property's, a method's, and a method parameter's — and that
/// list is `rule:attributes/attach-sites-and-forms`'.
///
/// A class constant's own groups are not among them, and that is the rule's
/// roster rather than an omission here.
fn own_attributes(
    groups: &[nvs_syntax::ast::AttributeGroup],
    members: &[nvs_syntax::ast::ClassMember],
    src: &SourceFile,
) -> Vec<ClassAttribute> {
    let mut out = Vec::new();
    push_attributes(&mut out, groups, "", "", src);
    for member in members {
        match &member.kind {
            ClassMemberKind::Property(p) => {
                let name = crate::strip_sigil(span_text(src, p.name));
                push_attributes(&mut out, &p.attributes, name, "", src);
            }
            ClassMemberKind::Method(m) => {
                let method = span_text(src, m.name);
                push_attributes(&mut out, &m.attributes, method, "", src);
                for param in &m.params {
                    let name = crate::strip_sigil(span_text(src, param.name));
                    push_attributes(&mut out, &param.attributes, method, name, src);
                }
            }
            _ => {}
        }
    }
    out
}

/// Appends one attach site's attributes to `out`, flattening the groups: two
/// `#[A] #[B]` lines and one `#[A, B]` attach the same two attributes to the
/// same declaration, so a roster that kept the grouping would be reporting
/// the source's line breaks.
fn push_attributes(
    out: &mut Vec<ClassAttribute>,
    groups: &[nvs_syntax::ast::AttributeGroup],
    member: &str,
    parameter: &str,
    src: &SourceFile,
) {
    for group in groups {
        for attr in &group.attributes {
            out.push(ClassAttribute {
                member: member.to_owned(),
                parameter: parameter.to_owned(),
                name: attr
                    .written_name()
                    .map_or_else(String::new, |span| span_text(src, span).to_owned()),
                name_span: attr.name.as_ref().map(|name| name.span),
                span: attr.span,
                fields: attr
                    .fields
                    .iter()
                    .map(|field| (span_text(src, field.name).to_owned(), None))
                    .collect(),
            });
        }
    }
}

/// Appends every class constant `qname` answers to `constants` — its own
/// first, then its superclass chain's, then any interface's.
///
/// [`flatten_methods`]' walk keyed on the name alone, which is what a
/// constant's own override rule is: a class redeclaring an inherited name
/// answers with its own value, and `Foo::BAR` in source resolves the same way
/// (`crate::consts::ConstTable::get`'s ancestor walk, which this mirrors so
/// the two never disagree about which declaration won).
fn flatten_constants<'a>(
    qname: &'a QName,
    graph: &'a ClassGraph,
    own: &'a FxHashMap<QName, Vec<ClassConstant>>,
    constants: &mut Vec<ClassConstant>,
    seen: &mut Seen<'a>,
) {
    if !seen.classes.insert(qname) {
        return;
    }
    if let Some(declared) = own.get(qname) {
        for constant in declared {
            if seen.names.insert((constant.name.as_str(), false)) {
                constants.push(constant.clone());
            }
        }
    }
    let Some(links) = graph.get(qname) else {
        return;
    };
    for parent in links.extends.iter().chain(links.implements.iter()) {
        flatten_constants(parent, graph, own, constants, seen);
    }
}

/// What one class's flattening walk has already taken: the classes it has
/// entered, which guards the cyclic `extends` the hierarchy pass has already
/// diagnosed, and the names it has collected, so the first declaration of a
/// name wins. A name is paired with a bit that only [`flatten_hooks`] sets,
/// because a hook is keyed on its property and its accessor together.
///
/// Both are sets, so a class of many members flattens in time linear in the
/// layout it ends up with. One pair of sets serves every walk of the table,
/// emptied before each ([`Seen::cleared`]), so it spends the room of the
/// largest walk's names. Each class still walks its own ancestors: its
/// layout is a full copy of everything it inherits, so reusing a parent's
/// layout would save a constant factor and nothing more.
#[derive(Default)]
struct Seen<'a> {
    classes: FxHashSet<&'a QName>,
    names: FxHashSet<(&'a str, bool)>,
}

impl<'a> Seen<'a> {
    /// These sets, emptied for the next walk, with their room kept.
    fn cleared(&mut self) -> &mut Self {
        self.classes.clear();
        self.names.clear();
        self
    }
}

/// Whether `modifiers` leave the member they decorate readable from outside its
/// class — one reading, shared by [`own_methods`] and [`own_properties`],
/// because a class's two rosters answering visibility differently is a
/// difference no caller could justify.
///
/// The absent case is `public`, on [`own_methods`]' terms above.
fn is_public(modifiers: &[Modifier]) -> bool {
    !modifiers.contains(&Modifier::Private) && !modifiers.contains(&Modifier::Protected)
}

/// Whether `modifiers` make the member they decorate `protected` — the second
/// of the two bits [`ClassLayout::protected_fields`] and [`ClassLayout::methods`]
/// carry, read from the keyword rather than derived from [`is_public`]'s
/// answer: `private` and `protected` are both "not public", and only one of
/// them is reached from a subclass's own bodies.
fn is_protected(modifiers: &[Modifier]) -> bool {
    modifiers.contains(&Modifier::Protected)
}

/// One declaration's own instance-property names, in declaration order, each
/// with the two bits that spell its visibility and the type it declares — a
/// written `public int $n;` and a promoted constructor parameter alike, each
/// where it stands among the members.
///
/// The visibility bits are [`own_methods`]' bits, read the same way by
/// [`is_public`] and [`is_protected`]: `rule:security/reflection-enforces-visibility`'s reflective read has to face the check ordinary
/// code faces, and nothing below this crate can see a keyword. The type rides
/// with it because the spelling is a keyword's neighbour and lives exactly as
/// long — see [`declared_type`] and [`ClassLayout::field_types`].
///
/// A promoted parameter occupies an ordinary slot, because it is an ordinary
/// property: `nvs_types::signatures` records its type and visibility and
/// `nvs_ir::lower` stores the argument into this slot at constructor entry.
/// Its place in the order is the `constructor` member's own, which is all
/// that "declaration order" can mean for it — nothing reads a slot by number
/// across two declarations, `flatten_fields` keying every field by name.
fn own_properties(members: &[nvs_syntax::ast::ClassMember], src: &SourceFile) -> Vec<OwnField> {
    members
        .iter()
        .flat_map(|member| match &member.kind {
            ClassMemberKind::Property(p) if !is_static(p) => {
                vec![(
                    crate::strip_sigil(span_text(src, p.name)).to_owned(),
                    is_public(&p.modifiers),
                    is_protected(&p.modifiers),
                    p.modifiers.contains(&Modifier::Readonly),
                    declared_type(src, Some(&p.ty)),
                )]
            }
            ClassMemberKind::Method(m) if span_text(src, m.name) == "constructor" => m
                .params
                .iter()
                .filter(|p| p.is_promoted())
                .map(|p| {
                    (
                        crate::strip_sigil(span_text(src, p.name)).to_owned(),
                        is_public(&p.modifiers),
                        is_protected(&p.modifiers),
                        p.modifiers.contains(&Modifier::Readonly),
                        declared_type(src, p.ty.as_ref()),
                    )
                })
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

/// One declaration's type as it is written, with every run of whitespace
/// flattened to a single space so a union broken across lines still reads as
/// one name — and the empty string where the declaration wrote none, which
/// `nvs_syntax::check_declarations` has already reported.
///
/// The written spelling rather than [`crate::ty::TypeInterner::describe`]'s
/// canonical one, because this pass resolves no types: it walks an AST and a
/// hierarchy, and taking the interned rendering would mean threading the
/// signature table through every caller to canonicalise a name a program's
/// author already wrote. What a reflective read then reports is the
/// declaration, which is the thing it is describing.
fn declared_type(src: &SourceFile, ty: Option<&nvs_syntax::ast::Type>) -> String {
    ty.map_or_else(String::new, |ty| {
        span_text(src, ty.span)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    })
}

fn is_static(p: &PropertyMember) -> bool {
    p.modifiers.contains(&Modifier::Static)
}

/// Appends `qname`'s slots to `fields`: its superclass chain's first, then its
/// own, each name once ([`Seen`]).
fn flatten_fields<'a>(
    qname: &'a QName,
    graph: &'a ClassGraph,
    own: &'a FxHashMap<QName, Vec<OwnField>>,
    added: &FxHashSet<QName>,
    fields: &mut Vec<OwnField>,
    seen: &mut Seen<'a>,
) {
    if !seen.classes.insert(qname) {
        return;
    }
    // A class has at most one `extends`; an interface may list several, and
    // none of them contributes a slot, so taking the whole list is correct for
    // both without a kind check.
    if let Some(links) = graph.get(qname) {
        for parent in &links.extends {
            flatten_fields(parent, graph, own, added, fields, seen);
        }
        // A revocable root's hidden slot comes before its own properties, so
        // it is slot 0 in every class of its tree. Only a root may implement
        // `Revocable`; one below the root is already an error, and gets none.
        if links.extends.is_empty()
            && links
                .implements
                .iter()
                .any(|interface| interface.as_str() == nvs_hir::interfaces::REVOCABLE)
            && seen
                .names
                .insert((nvs_runtime::revoke::HIDDEN_SLOT_NAME, false))
        {
            fields.push((
                nvs_runtime::revoke::HIDDEN_SLOT_NAME.to_owned(),
                false,
                false,
                false,
                String::new(),
            ));
        }
    }
    if let Some(names) = own.get(qname) {
        for slot in names {
            // A subclass redeclaring an inherited property names the same
            // slot rather than claiming a second one — PHP's own behaviour,
            // and the only one under which a `FieldGet` naming the *declaring*
            // class stays valid for every subclass. The ancestor's visibility
            // is the slot's too, for the same reason it is one slot: there is
            // one field, so there is one answer to who may read it, and the
            // narrower one is the safe direction for a question `rule:security/reflection-enforces-visibility`
            // makes a privilege check. The declared type is the subclass's own:
            // a redeclaration keeps the ancestor's exact type, unless it is
            // `covariant`, and then this class's instances take only the
            // narrower one, which a reflective read and an erased write's test
            // read from this class's descriptor
            // (`rule:classes/a-covariant-type-is-checked-where-a-value-enters`).
            if seen.names.insert((slot.0.as_str(), false)) {
                fields.push(slot.clone());
            } else if let Some(inherited) = fields.iter_mut().find(|field| field.0 == slot.0) {
                inherited.4.clone_from(&slot.4);
            }
        }
    }
    // The added slot comes after the class's own properties, in its own part
    // of the layout, so every subclass has it at the same index. A subclass
    // that a block also extends shares the slot it inherited.
    if added.contains(qname) && seen.names.insert((nvs_runtime::ADDED_SLOT_NAME, false)) {
        fields.push((
            nvs_runtime::ADDED_SLOT_NAME.to_owned(),
            false,
            false,
            false,
            String::new(),
        ));
    }
}

/// Appends every method `qname` answers to `methods`, as `(name, declaring
/// class label, is `public`, is `protected`, parameter names)` — its own
/// first, then its
/// superclass chain's, then any interface default it inherits. The first entry
/// for a name wins, which is what makes an override beat the declaration it
/// overrides, and it carries that declaration's own visibility and parameter
/// spellings with it.
///
/// `seen` is [`Seen`], as in [`flatten_fields`].
fn flatten_methods<'a>(
    qname: &'a QName,
    graph: &'a ClassGraph,
    own: &'a OwnMethods,
    methods: &mut Vec<MethodEntry>,
    seen: &mut Seen<'a>,
) {
    if !seen.classes.insert(qname) {
        return;
    }
    if let Some(names) = own.get(qname) {
        for (name, public, protected, params, param_types) in names {
            if seen.names.insert((&**name, false)) {
                methods.push((
                    Arc::clone(name),
                    qname.shared(),
                    *public,
                    *protected,
                    Arc::clone(params),
                    Arc::clone(param_types),
                ));
            }
        }
    }
    let Some(links) = graph.get(qname) else {
        return;
    };
    // `extends` before `implements`: a superclass's concrete method beats an
    // interface default of the same name, and is not a conflict
    // (`rule:classes/member-conflict-is-an-error`). Two interfaces that both
    // supply the method are `E0859`, so a program that lowers reaches one.
    for parent in links.extends.iter().chain(links.implements.iter()) {
        flatten_methods(parent, graph, own, methods, seen);
    }
}

/// Appends every property hook `qname` answers to `hooks`, as `(property
/// name, hook label, is the `set` accessor)` — its own first, then its
/// superclass chain's, then any interface's.
///
/// [`flatten_methods`]' walk, keyed on the *pair* rather than on a name: a
/// class that hooks only the `set` of a property its superclass hooks both
/// accessors of answers its own `set` and the inherited `get`, which is what
/// overriding one accessor means.
fn flatten_hooks<'a>(
    qname: &'a QName,
    graph: &'a ClassGraph,
    own: &'a FxHashMap<QName, Vec<(String, String, bool)>>,
    hooks: &mut Vec<(String, String, bool)>,
    seen: &mut Seen<'a>,
) {
    if !seen.classes.insert(qname) {
        return;
    }
    if let Some(declared) = own.get(qname) {
        for (property, label, set) in declared {
            if seen.names.insert((property.as_str(), *set)) {
                hooks.push((property.clone(), label.clone(), *set));
            }
        }
    }
    let Some(links) = graph.get(qname) else {
        return;
    };
    for parent in links.extends.iter().chain(links.implements.iter()) {
        flatten_hooks(parent, graph, own, hooks, seen);
    }
}

/// Appends every class and interface `qname` is a subtype of — transitively,
/// excluding `qname` itself — to `conforms`.
fn collect_conforms<'a>(
    qname: &QName,
    graph: &'a ClassGraph,
    conforms: &mut Vec<&'a QName>,
    entered: &mut FxHashSet<&'a QName>,
) {
    let Some(links) = graph.get(qname) else {
        return;
    };
    for parent in links.extends.iter().chain(links.implements.iter()) {
        if !entered.insert(parent) {
            continue;
        }
        conforms.push(parent);
        collect_conforms(parent, graph, conforms, entered);
    }
}

#[cfg(test)]
mod tests {
    use nvs_diagnostics::{Diagnostics, SourceMap};
    use nvs_hir::resolve_file;
    use nvs_syntax::parse_file;

    use super::*;

    /// Parses and resolves `src`, then builds its layout table.
    fn layouts(src: &str) -> ClassLayoutTable {
        let mut map = SourceMap::new();
        let file = map.add("t.nvs", src);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to parse: {diags:?}");
        let module = resolve_file(&stmts, map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to resolve: {diags:?}");
        build_class_layouts(
            &[crate::ProgramFile {
                src: map.file(file),
                stmts: &stmts,
            }],
            &module.graph,
        )
    }

    #[test]
    fn a_plain_class_gets_its_properties_in_declaration_order() {
        let table = layouts(
            "<?nvs\nclass Point {\n  public int $x;\n  public int $y;\n  \
             function constructor(int $x, int $y) { $this->x = $x; $this->y = $y; }\n}\n",
        );
        let layout = table.get("Point").expect("Point has a layout");
        assert_eq!(layout.fields, ["x", "y"]);
        assert_eq!(layout.slot_of("x"), Some(0));
        assert_eq!(layout.slot_of("y"), Some(1));
        assert_eq!(layout.slot_of("z"), None);
        assert!(layout.conforms.is_empty());
    }

    // covers: lang:classes/revocable-objects
    #[test]
    fn a_class_that_is_not_revocable_has_no_hidden_slot() {
        let table = layouts(
            "<?nvs\nclass Plain {\n  public int $a = 0;\n}\n\
             class Root implements Revocable {\n  public int $a = 0;\n}\n\
             class Leaf extends Root {\n  public int $b = 0;\n}\n",
        );
        let hidden = nvs_runtime::revoke::HIDDEN_SLOT_NAME;
        let plain = table.get("Plain").expect("Plain has a layout");
        assert_eq!(plain.fields, ["a"]);
        assert_eq!(plain.slot_of("a"), Some(0));
        let root = table.get("Root").expect("Root has a layout");
        assert_eq!(root.fields, [hidden, "a"]);
        let leaf = table.get("Leaf").expect("Leaf has a layout");
        assert_eq!(leaf.fields, [hidden, "a", "b"]);
        assert_eq!(leaf.slot_of("a"), root.slot_of("a"));
    }

    // covers: lang:classes/an-extend-block-adds-members-to-a-type
    #[test]
    fn added_slot_is_absent_where_no_block_adds_a_property() {
        let table = layouts(
            "<?nvs\nclass Base {\n  public int $a = 0;\n}\n\
             class Leaf extends Base {\n  public int $b = 0;\n}\n\
             class Other {\n  public int $c = 0;\n}\n\
             class Plain {\n  public int $x = 0;\n}\n\
             extend Base as Tags {\n  public ?string $tag = null;\n}\n\
             extend Other as Sizes {\n  public int $twice {\n    get => $this->c * 2;\n  }\n}\n",
        );
        let added = nvs_runtime::ADDED_SLOT_NAME;
        let base = table.get("Base").expect("Base has a layout");
        assert_eq!(base.fields, ["a", added]);
        let leaf = table.get("Leaf").expect("Leaf has a layout");
        assert_eq!(leaf.fields, ["a", added, "b"]);
        assert_eq!(leaf.slot_of(added), base.slot_of(added));
        // A computed property stores nothing, so its block gives no slot.
        let other = table.get("Other").expect("Other has a layout");
        assert_eq!(other.fields, ["c"]);
        let plain = table.get("Plain").expect("Plain has a layout");
        assert_eq!(plain.fields, ["x"]);
    }

    #[test]
    fn an_abstract_class_and_an_interface_are_laid_out_with_no_instances() {
        let table = layouts(
            "<?nvs\ninterface Named {\n  public function name(): string;\n}\n\
             abstract class Animal {\n  public int $legs = 4;\n}\n\
             class Dog extends Animal implements Named {\n  \
             public function name(): string { return 'Rex'; }\n}\n\
             class Plain {\n  public int $x = 0;\n}\n",
        );
        for name in ["Named", "Animal", "Stringable"] {
            let layout = table.get(name).expect("every name has a layout");
            assert!(layout.no_instances, "{name} has no instances");
        }
        for name in ["Dog", "Plain", "LogicError"] {
            let layout = table.get(name).expect("every name has a layout");
            assert!(!layout.no_instances, "{name} has instances");
        }
    }

    #[test]
    fn a_subclass_slots_follow_its_parents() {
        let table = layouts(
            "<?nvs\nclass Animal {\n  public int $legs;\n  \
             function constructor(int $legs) { $this->legs = $legs; }\n}\n\
             class Dog extends Animal {\n  public string $name;\n  \
             function constructor(string $name) { parent::constructor(4); $this->name = $name; }\n}\n",
        );
        assert_eq!(table.get("Animal").expect("Animal").fields, ["legs"]);
        let dog = table.get("Dog").expect("Dog");
        assert_eq!(dog.fields, ["legs", "name"]);
        assert_eq!(dog.slot_of("legs"), Some(0));
        assert_eq!(dog.slot_of("name"), Some(1));
        assert_eq!(dog.conforms, ["Animal"]);
    }

    #[test]
    fn three_levels_stack_in_declaration_order() {
        let table = layouts(
            "<?nvs\nclass A { public int $a; function constructor() { $this->a = 1; } }\n\
             class B extends A { public int $b; function constructor() { $this->b = 2; } }\n\
             class C extends B { public int $c; function constructor() { $this->c = 3; } }\n",
        );
        assert_eq!(table.get("C").expect("C").fields, ["a", "b", "c"]);
        assert_eq!(table.get("C").expect("C").conforms, ["B", "A"]);
    }

    #[test]
    fn an_interface_has_an_entry_with_no_slots() {
        let table = layouts(
            "<?nvs\ninterface Greets { public function greet(): string; }\n\
             class Dog implements Greets {\n  public string $name;\n  \
             function constructor(string $name) { $this->name = $name; }\n  \
             public function greet(): string { return $this->name; }\n}\n",
        );
        let greets = table.get("Greets").expect("Greets has a layout");
        assert!(greets.fields.is_empty());
        assert_eq!(table.get("Dog").expect("Dog").conforms, ["Greets"]);
    }

    /// The four `nvs_hir::interfaces` names have no source declaration at
    /// all, so without the seeding in [`build_class_layouts`] an implementor's
    /// `conforms` would name a label the table has no entry for — and
    /// `nvs-codegen` drops exactly those edges, leaving `$m is Stringable`
    /// with nothing to test against.
    #[test]
    fn a_reserved_global_interface_has_an_entry_and_an_implementor_keeps_the_edge() {
        let table = layouts(
            "<?nvs\nclass Money implements Stringable {\n  \
             public function toString(): string { return \"m\"; }\n}\n\
             class Coin extends Money {\n}\n",
        );
        for (name, _) in nvs_hir::interfaces::RESERVED {
            let layout = table.get(name).expect("a reserved interface has a layout");
            assert!(layout.fields.is_empty(), "{name} claims a slot");
        }
        assert_eq!(table.get("Money").expect("Money").conforms, ["Stringable"]);
        assert_eq!(
            table.get("Coin").expect("Coin").conforms,
            ["Money", "Stringable"]
        );
    }

    #[test]
    fn an_interfaces_own_parents_are_flattened_in() {
        let table = layouts(
            "<?nvs\ninterface Named { public function name(): string; }\n\
             interface Greets extends Named { public function greet(): string; }\n\
             class Dog implements Greets {\n  \
             public function name(): string { return \"rex\"; }\n  \
             public function greet(): string { return \"woof\"; }\n}\n",
        );
        let dog = table.get("Dog").expect("Dog");
        assert_eq!(dog.conforms, ["Greets", "Named"]);
    }

    #[test]
    fn a_static_property_claims_no_slot() {
        let table = layouts(
            "<?nvs\nclass Counter {\n  public static int $total;\n  public int $count;\n  \
             function constructor() { $this->count = 0; }\n}\n",
        );
        assert_eq!(table.get("Counter").expect("Counter").fields, ["count"]);
    }

    #[test]
    fn a_namespaced_class_is_keyed_by_its_full_label() {
        let table = layouts(
            "<?nvs\nnamespace App\\Model;\nclass User {\n  public string $email;\n  \
             function constructor(string $email) { $this->email = $email; }\n}\n",
        );
        assert!(table.get("User").is_none());
        assert_eq!(
            table.get("App\\Model\\User").expect("User").fields,
            ["email"]
        );
    }

    #[test]
    fn a_redeclared_property_reuses_its_inherited_slot() {
        let table = layouts(
            "<?nvs\nclass A { public int $v; function constructor() { $this->v = 1; } }\n\
             class B extends A { public int $v; public int $w; \
             function constructor() { $this->v = 2; $this->w = 3; } }\n",
        );
        assert_eq!(table.get("B").expect("B").fields, ["v", "w"]);
    }

    /// A host classifies a finished ending by the marker's *name*, because the
    /// crate that answers the question depends on `nvs-runtime` and on no part
    /// of the compiler — `nvs_runtime::FINISH_MARKER_NAME` says so at the
    /// spelling itself, and `nvs_stdlib::script` re-exports it.
    /// This crate sees both sides, so this is where the two are held together:
    /// without it, renaming the class the compiler declares would leave every
    /// finish reported as an uncaught throw and no build would say so.
    #[test]
    fn the_marker_the_runtime_classifies_by_is_the_one_the_compiler_declares() {
        assert_eq!(
            nvs_stdlib::script::FINISH_MARKER_NAME,
            nvs_hir::errors::FINISH_MARKER
        );
    }

    /// A file declaring nothing still gets both rosters no source declares,
    /// and nothing else — `nvs_hir::errors`' classes and
    /// `nvs_hir::interfaces`' interfaces exist in every program, with the
    /// exception root's four slots inherited at the same indices by every one
    /// of its subclasses.
    #[test]
    fn a_file_declaring_nothing_yields_exactly_the_two_compiler_owned_rosters() {
        let table = layouts("<?nvs\necho \"hi\";\n");
        assert_eq!(
            table.len(),
            nvs_hir::errors::TREE.len() + nvs_hir::interfaces::RESERVED.len()
        );
        for (name, _) in nvs_hir::errors::TREE {
            let layout = table.get(name).unwrap_or_else(|| panic!("{name}"));
            // The exception root's own row *is* `PROPERTIES` and every row
            // under it adds to those. The finish marker is the row under
            // nothing, so it carries no slot at all — not even `backtrace`,
            // which is the property a `catch` would have read off it.
            let marker = *name == nvs_hir::errors::FINISH_MARKER;
            let mut want: Vec<&str> = if marker {
                Vec::new()
            } else {
                nvs_hir::errors::PROPERTIES.to_vec()
            };
            if *name != nvs_hir::errors::ROOT {
                want.extend(nvs_hir::errors::own_properties(name));
            }
            assert_eq!(layout.fields, want, "{name}");
            assert_eq!(
                layout.slot_of("backtrace"),
                if marker { None } else { Some(2) },
                "{name}"
            );
        }
        assert_eq!(
            table
                .get("ParseError")
                .expect("ParseError")
                .slot_of("issues"),
            Some(nvs_hir::errors::ISSUES_SLOT)
        );
    }

    /// A long chain that meets one interface at every level lists each ancestor once, nearest
    /// first, and the interface where the walk first reaches it.
    #[test]
    fn a_long_chain_conforms_to_each_ancestor_once_and_in_order() {
        use std::fmt::Write as _;
        const LINKS: usize = 40;
        let mut src = String::from("<?nvs\ninterface Named {}\nclass C0 implements Named {}\n");
        for at in 1..LINKS {
            writeln!(src, "class C{at} extends C{} implements Named {{}}", at - 1)
                .expect("a string takes every write");
        }
        let table = layouts(&src);
        let last = format!("C{}", LINKS - 1);
        let mut want: Vec<String> = (0..LINKS - 1).rev().map(|at| format!("C{at}")).collect();
        want.push("Named".to_owned());
        assert_eq!(table.get(&last).expect("the last class").conforms, want);
    }

    /// A user class extending the tree gets its own slots *after* the root's,
    /// which is what makes `nvs_runtime::throwable`'s fixed slot indices hold.
    #[test]
    fn a_user_exception_class_appends_its_slots_after_the_roots() {
        let table = layouts("<?nvs\nclass MyError extends IOError { public int $code; }\n");
        let layout = table.get("MyError").expect("MyError");
        assert_eq!(
            layout.fields,
            ["message", "previous", "backtrace", "location", "code"]
        );
        assert_eq!(layout.conforms, ["IOError", "RuntimeError", "Throwable"]);
    }
}
