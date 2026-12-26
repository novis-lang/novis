//! Seeding the checker's signature table with the loaded extension set.
//!
//! `rule:packaging/extension-calls-are-statically-typed`: each manifest's class becomes the same
//! [`ClassSignature`](crate::signatures::ClassSignature) a `Core` class becomes, its methods
//! `static` and public, and its parameter qualifiers in the [`MethodSig`] fields a `Core` row
//! fills. From there a call is checked by the machinery every other call goes through — arity,
//! each argument against its parameter, `crate::expr::quals`' admission — with no extension branch
//! anywhere (`rule:security/extension-manifest-only-tightens`).
//!
//! **A layer of its own, never part of the native base.** [`crate::core_lib::base`] is built once
//! per process from the binary's own registry. The extension set is the configuration's, so
//! [`seed`] runs in [`build_signatures`](crate::signatures::build_signatures) for every check,
//! after the natives and before any user declaration is collected. It spends one signature per
//! loaded class per check, and nothing for a program checked with no set. The built-in
//! components' manifests are the binary's, so their classes are built once per process
//! ([`BuiltIns`]), and a check whose set starts with them shares those classes.
//!
//! **A built-in component's manifest class is its engine**, and [`seed`] records it with the
//! component's name and the class's card ([`ClassSignature::engine`](crate::signatures::ClassSignature::engine)). A call to it outside
//! the component's own Novis source does not compile
//! (`rule:packaging/a-components-engine-class-is-internal`).
//!
//! **What a manifest declares, read the way it only tightens:**
//!
//! - A parameter with `"sink": true` is [`Qual::Sink`], which refuses a `tainted` argument. Every
//!   other parameter is [`Qual::Contagious`] (`rule:security/extension-contagion`): a `tainted`
//!   argument is accepted, and every `string` and `bytes` in the result is `tainted`, the fields
//!   of a shape included ([`RareSig::contagious_return`]). A result with neither in it refuses
//!   the argument, as a `Core` row's does, and so does a result with a `Core\Uri` in it, because
//!   a class has no `tainted` form. A built-in component's engine is no exception.
//! - A method with `"source": true` returns its type made `tainted`, the fields of a shape
//!   included, so its result is `tainted` whatever its arguments are.
//! - A `secret` argument is refused at every parameter, sink or not, because neither mark is
//!   [`Qual::Reveal`] (`rule:security/secret-does-not-cross-an-extension`). The code is the one a
//!   `Core` parameter that refuses `secret` gives. A `mixed` parameter admits one by type, so
//!   `crate::expr::quals::reject_secret_extension_argument` refuses it at the call.
//! - A method declared `secret`, a type outside `rule:packaging/a-value-crosses-as-its-wit-type`'s
//!   table, or a constant whose
//!   value is not of its type, leaves the method or the constant out. The loader has already
//!   refused such a manifest; a reader that meets one anyway makes the member unknown, which only
//!   rejects calls. [`hir_classes`] reads the same filter, so name resolution and the signature
//!   table agree on which members exist.
//! - `array<K, V>` is interned as `array<V>`: a Novis `array` is already keyed, and `K` is only
//!   what the WIT list of pairs carries.
//! - A closed union of shapes is the union of its shapes, and a `Core` value class is that class.
//! - **An enum the manifest declares is an `int`-backed Novis enum** named in the extension
//!   class's namespace: `Unit` in the manifest of `Shop\Ledger` is `Shop\Unit`. One that names an
//!   owner is a member of that class, as an enum a class body declares is: `Unit` owned by `Map`
//!   is `Shop\Map::Unit` ([`enum_name`]). Its cases are
//!   numbered from `0` in the manifest's order, and that number is what a case is at run time, so
//!   the host crosses a case by its position in the manifest's list (`nvs_ext::convert`).
//!   [`seed_enums`] puts it in the enum table a declared enum is in, so a case, a `match` and
//!   `cases()` read it with no extension branch, and [`hir_classes`] declares it with its cases.
//! - **A resource the manifest declares is a class** named in the extension class's namespace, as
//!   an enum is: `Route` in the manifest of `Shop\Ledger` is `Shop\Route`. It has no members, so a
//!   program can hold one, pass it and test it, and do nothing else with it; [`hir_classes`]
//!   declares it, and `new` on it does not compile because nothing gives it a constructor.
//!
//!   **At run time a resource is an object of a class the runtime makes for its name**
//!   (`nvs_stdlib::ext_record::resource`): one slot, the number the request kept it under, which
//!   no program can read because the class declares no property. It crosses back as that number,
//!   and the request refuses one it does not keep for that type. The object is an ordinary
//!   instance, so its refcount and its release are every object's. What it spends: one descriptor
//!   per resource class name for the life of the process, and one two-slot object per resource a
//!   request holds.

use std::sync::Arc;

use nvs_config::Cap;
use nvs_ext::manifest::{Enum, Manifest, Method};
use nvs_ext::types::{Field, NovisType};
use nvs_hir::{ExtensionClass, ExtensionFile, QName};
use nvs_stdlib::registry::{ParamText, Qual};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::defaults::ConstArg;
use crate::enums::{EnumBacking, EnumInfo, EnumTable, EnumValue};
use crate::signatures::{ConstSig, MethodSig, RareSig, SignatureTable};
use crate::ty::{ShapeField, Ty, TypeId, TypeInterner};

/// The classes of `manifests` as name resolution reads them: each class's name, the methods and
/// constants [`seed`] gives it a signature for, and on the manifest's class the source files its
/// extension carries.
#[must_use]
pub fn hir_classes(manifests: &[Arc<Manifest>]) -> Vec<ExtensionClass> {
    let built = BuiltIns::built(manifests);
    let prefix = built_in_prefix(manifests).map_or(0, <[_]>::len);
    let mut read = Vec::new();
    let mut classes = Vec::new();
    for (at, manifest) in manifests.iter().enumerate() {
        let name = QName::parse(&manifest.class);
        let built_class = built.and_then(|built| built.class(&name));
        let (methods, consts) = if let Some(sig) = built_class {
            let methods = manifest
                .methods
                .iter()
                .filter(|method| sig.methods.contains_key(method.name.as_str()))
                .map(|method| method.name.clone())
                .collect();
            let consts = manifest
                .consts
                .iter()
                .filter(|constant| sig.constants.contains_key(constant.name.as_str()))
                .map(|constant| constant.name.clone())
                .collect();
            (methods, consts)
        } else {
            let accepted = Accepted::of(manifest);
            let methods = accepted
                .methods
                .iter()
                .map(|(at, _)| manifest.methods[*at].name.clone())
                .collect();
            let consts = accepted
                .consts
                .iter()
                .map(|(at, ..)| manifest.consts[*at].name.clone())
                .collect();
            if at < prefix {
                read.push(accepted);
            }
            (methods, consts)
        };
        classes.push(ExtensionClass {
            name,
            methods,
            consts,
            source: manifest
                .source
                .iter()
                .map(|file| ExtensionFile {
                    path: file.path.clone(),
                    text: file.text.clone(),
                })
                .collect(),
            component: manifest.builtin.clone(),
        });
        classes.extend(manifest.enums.iter().map(|declared| ExtensionClass {
            name: enum_name(manifest, declared),
            methods: Vec::new(),
            consts: declared.cases.clone(),
            source: Vec::new(),
            component: manifest.builtin.clone(),
        }));
        classes.extend(manifest.resources.iter().map(|declared| ExtensionClass {
            name: declared_name(manifest, &declared.name),
            methods: Vec::new(),
            consts: Vec::new(),
            source: Vec::new(),
            component: manifest.builtin.clone(),
        }));
    }
    if built.is_none() && read.len() == prefix && prefix > 0 {
        Accepted::hand_over(&manifests[..prefix], read);
    }
    classes
}

/// Adds every enum `manifests` declare to `table`, each case numbered by its position.
///
/// The built-in manifests a set starts with are the binary's, so their enums are built once per
/// process ([`BuiltInEnums`]) and the table reads them in place. The rest are built here, for
/// this table.
pub(crate) fn seed_enums(table: &mut EnumTable, manifests: &[Arc<Manifest>]) {
    let shared = BuiltInEnums::of(manifests).map_or(0, |kept| {
        table.share_built_ins(&kept.by_name);
        kept.manifests.len()
    });
    for manifest in &manifests[shared..] {
        for (qname, info) in enums_of(manifest) {
            table.insert(qname, info);
        }
    }
}

/// Every enum `manifest` declares, by its full name, each case numbered by its position.
fn enums_of(manifest: &Manifest) -> impl Iterator<Item = (QName, EnumInfo)> {
    manifest.enums.iter().map(|declared| {
        let cases = declared
            .cases
            .iter()
            .zip(0_i64..)
            .map(|(case, value)| (case.clone(), EnumValue::Int(value)))
            .collect();
        let info = EnumInfo {
            backing: EnumBacking::Int,
            cases,
            written: FxHashSet::default(),
        };
        (enum_name(manifest, declared), info)
    })
}

/// The built-in components' enums, built once per process.
///
/// Every check built them again, and in the language server every index part did. The first set
/// that starts with built-in manifests builds them here, and every enum table of a set that
/// starts with the same manifests reads them in place.
///
/// **What it spends:** one copy of the built-in enums for the life of the process. Only the
/// first set is kept.
struct BuiltInEnums {
    /// The manifests the enums were built from, in the set's order.
    manifests: Vec<Arc<Manifest>>,
    /// Their enums, by full name. A later manifest's enum replaces an earlier one's.
    by_name: FxHashMap<QName, EnumInfo>,
}

impl BuiltInEnums {
    /// The process's built-in enums, when `extensions` starts with the manifests they were built
    /// from.
    fn of(extensions: &[Arc<Manifest>]) -> Option<&'static Self> {
        static ENUMS: std::sync::OnceLock<BuiltInEnums> = std::sync::OnceLock::new();
        let set = built_in_prefix(extensions)?;
        let kept = ENUMS.get_or_init(|| {
            let _quiet = nvs_footprint::Quiet::new();
            Self {
                manifests: set.to_vec(),
                by_name: set.iter().flat_map(|manifest| enums_of(manifest)).collect(),
            }
        });
        same_set(&kept.manifests, set).then_some(kept)
    }
}

/// The full name of the type `short` that `manifest` declares: `short` in the namespace of the
/// manifest's class.
#[must_use]
pub fn declared_name(manifest: &Manifest, short: &str) -> QName {
    QName::parse(&manifest.class).sibling(short)
}

/// The full name of the enum `declared` that `manifest` declares, under its owner when it has one
/// ([`Manifest::enum_name`]).
#[must_use]
pub fn enum_name(manifest: &Manifest, declared: &Enum) -> QName {
    QName::parse(&manifest.enum_name(declared))
}

/// The full name of the enum a signature of `manifest` writes as `short`.
fn enum_named(manifest: &Manifest, short: &str) -> QName {
    manifest
        .enums
        .iter()
        .find(|declared| declared.name == short)
        .map_or_else(
            || declared_name(manifest, short),
            |declared| enum_name(manifest, declared),
        )
}

/// A table holding the classes of `manifests` and nothing else, for a reader that asks about the
/// set alone: what a method's signature is, with no program around it.
#[must_use]
pub fn signatures(manifests: &[Arc<Manifest>], interner: &mut TypeInterner) -> SignatureTable {
    let mut table = SignatureTable::new();
    seed(&mut table, interner, manifests);
    table
}

/// The built-in components' classes, built once per process.
///
/// The built-in manifests are the binary's own, so every check that loads them would build the
/// same classes. The first set that starts with built-in manifests builds them here, over the
/// `Core` base, and every later set that starts with the same manifests shares them. A set that
/// starts with other built-in manifests builds its own, as before.
///
/// **What it spends:** one copy of the built-in classes and of the types they name, for the life
/// of the process. Each check that used to build and free that copy now shares it.
pub(crate) struct BuiltIns {
    /// The manifests the classes were built from, in the set's order.
    manifests: Vec<Arc<Manifest>>,
    /// The types the classes name, over the `Core` base. A check's interner sits on it.
    pub(crate) interner: TypeInterner,
    /// Each class the manifests declare, with what [`seed`] records for it.
    classes: Vec<(QName, Arc<crate::signatures::ClassSignature>)>,
}

impl BuiltIns {
    /// The process's built-in classes, when `extensions` starts with the manifests they were
    /// built from. `None` for a set with no built-in manifest first.
    pub(crate) fn of(extensions: &[Arc<Manifest>]) -> Option<&'static Self> {
        let set = built_in_prefix(extensions)?;
        let built = BUILT_INS.get_or_init(|| Self::build(set));
        same_set(&built.manifests, set).then_some(built)
    }

    /// The process's built-in classes when they are built already and `extensions` starts with
    /// their manifests. It builds nothing, so name resolution can read the classes without
    /// building the `Core` base first.
    fn built(extensions: &[Arc<Manifest>]) -> Option<&'static Self> {
        let set = built_in_prefix(extensions)?;
        let built = BUILT_INS.get()?;
        same_set(&built.manifests, set).then_some(built)
    }

    /// The class named `name`, when it is one of the built-in classes.
    fn class(&self, name: &QName) -> Option<&crate::signatures::ClassSignature> {
        self.classes
            .iter()
            .find(|(qname, _)| qname == name)
            .map(|(_, sig)| &**sig)
    }

    fn build(set: &[Arc<Manifest>]) -> Self {
        let _quiet = nvs_footprint::Quiet::new();
        let mut interner = TypeInterner::new();
        interner.layer_over(&crate::core_lib::base().interner);
        let mut table = SignatureTable::new();
        let read = Accepted::take_over(set);
        seed_read(&mut table, &mut interner, set, read);
        Self {
            manifests: set.to_vec(),
            interner,
            classes: table.into_shared_classes(),
        }
    }

    /// Puts every built-in class into `table`, shared, and returns how many manifests of the set
    /// that covers.
    pub(crate) fn seed(&self, table: &mut SignatureTable) -> usize {
        for (qname, sig) in &self.classes {
            table.seed_shared(qname.clone(), Arc::clone(sig));
        }
        self.manifests.len()
    }
}

/// The process's built-in classes, once the first check that loads them builds them.
static BUILT_INS: std::sync::OnceLock<BuiltIns> = std::sync::OnceLock::new();

/// What the first [`hir_classes`] call read from the built-in manifests, until [`BuiltIns`]
/// takes it.
///
/// Reading a member's types from its text allocates. Name resolution and the built-in classes
/// both need what the built-in manifests' types admit, and name resolution runs first, before
/// the `Core` base exists. So it hands what it read to the build, which reads none of it again.
///
/// **What it spends:** the built-in methods' parsed types, from the first name resolution
/// until the first check builds the classes. A process that never checks keeps them, once.
static HANDED_OVER: parking_lot::Mutex<Option<HandedOver>> = parking_lot::Mutex::new(None);

/// The built-in manifests [`hir_classes`] read, with each one's members in the same order.
type HandedOver = (Vec<Arc<Manifest>>, Vec<Accepted>);

/// The built-in manifests `extensions` starts with, or `None` when it starts with none.
fn built_in_prefix(extensions: &[Arc<Manifest>]) -> Option<&[Arc<Manifest>]> {
    let count = extensions
        .iter()
        .take_while(|manifest| manifest.builtin.is_some())
        .count();
    extensions.get(..count).filter(|set| !set.is_empty())
}

/// Whether `kept` and `given` are the same manifests in the same order.
fn same_set(kept: &[Arc<Manifest>], given: &[Arc<Manifest>]) -> bool {
    kept.len() == given.len()
        && kept
            .iter()
            .zip(given)
            .all(|(kept, given)| Arc::ptr_eq(kept, given) || kept == given)
}

/// The members of one manifest that [`seed`] gives a signature: each method's and each
/// constant's position in the manifest, with the types its text gives.
struct Accepted {
    /// Every method whose types are all in the table, with those types.
    methods: Vec<(usize, Types)>,
    /// Every constant whose type is in the table and whose value is of that type.
    consts: Vec<(usize, NovisType, ConstArg)>,
}

impl Accepted {
    /// What `manifest` declares that its types admit.
    fn of(manifest: &Manifest) -> Self {
        let methods = manifest
            .methods
            .iter()
            .enumerate()
            .filter_map(|(at, method)| {
                if method.secret {
                    return None;
                }
                let params = method
                    .params
                    .iter()
                    .map(|param| typed(manifest, &param.ty))
                    .collect::<Option<Vec<_>>>()?;
                let returns = match method.returns.as_str() {
                    "void" => None,
                    text => Some(typed(manifest, text)?),
                };
                Some((at, Types { params, returns }))
            })
            .collect();
        let consts = manifest
            .consts
            .iter()
            .enumerate()
            .filter_map(|(at, constant)| {
                let ty = typed(manifest, &constant.ty)?;
                let value = const_value(&ty, &constant.value)?;
                Some((at, ty, value))
            })
            .collect();
        Self { methods, consts }
    }

    /// Keeps what was read from the built-in manifests `set` for [`Self::take_over`], unless
    /// something was handed over already.
    fn hand_over(set: &[Arc<Manifest>], read: Vec<Self>) {
        let mut slot = HANDED_OVER.lock();
        if slot.is_none() {
            *slot = Some((set.to_vec(), read));
        }
    }

    /// What [`Self::hand_over`] kept, when it was read from `set`. The slot is emptied either
    /// way, so the parsed types live no longer than the build that needs them.
    fn take_over(set: &[Arc<Manifest>]) -> Option<Vec<Self>> {
        let (kept, read) = HANDED_OVER.lock().take()?;
        same_set(&kept, set).then_some(read)
    }
}

/// Adds the class of every manifest in `manifests` to `table`.
pub(crate) fn seed(
    table: &mut SignatureTable,
    interner: &mut TypeInterner,
    manifests: &[Arc<Manifest>],
) {
    seed_read(table, interner, manifests, None);
}

/// [`seed`], with `read` holding each manifest's members when they were read already.
fn seed_read(
    table: &mut SignatureTable,
    interner: &mut TypeInterner,
    manifests: &[Arc<Manifest>],
    read: Option<Vec<Accepted>>,
) {
    let mut read = read.map(Vec::into_iter);
    for manifest in manifests {
        let accepted = read
            .as_mut()
            .and_then(Iterator::next)
            .unwrap_or_else(|| Accepted::of(manifest));
        let qname = QName::parse(&manifest.class);
        let mut sigs = FxHashMap::default();
        for (at, types) in &accepted.methods {
            let method = &manifest.methods[*at];
            sigs.insert(
                method.name.clone(),
                method_sig(manifest, method, types, interner),
            );
        }
        table.seed_class(qname.clone(), FxHashMap::default(), sigs);
        let constants = accepted
            .consts
            .into_iter()
            .map(|(at, ty, value)| {
                let ty = lower(manifest, &ty, interner);
                (
                    manifest.consts[at].name.clone(),
                    ConstSig {
                        ty,
                        value: Some(value),
                        refused: false,
                        visibility: nvs_syntax::ast::Visibility::Public,
                    },
                )
            })
            .collect();
        table.seed_constants(qname.clone(), constants);
        if let Some(component) = &manifest.builtin {
            table.seed_engine(
                qname.clone(),
                component.clone(),
                manifest.help.clone().unwrap_or_default(),
            );
        } else if let Some((namespace, _)) = manifest.class.rsplit_once('\\') {
            table.seed_third_party_namespace(namespace.to_owned());
        }
        table.seed_requests(qname.clone(), implied_capabilities(manifest));
        table.seed_extension(qname);
        for declared in &manifest.resources {
            let qname = declared_name(manifest, &declared.name);
            table.seed_class(qname.clone(), FxHashMap::default(), FxHashMap::default());
            table.seed_extension(qname);
        }
    }
}

/// The capabilities a caller of `manifest`'s class needs on its `[grants]` line, in
/// [`Cap::ALL`]'s order: `fs.read` for a `read` or a `write` request, `fs.write` for a `write`
/// one, and `net.connect` for a `connect` one. A `write` root is opened read-write, so it needs
/// both (`rule:security/extension-grants-are-an-intersection`). The manifest requests for the
/// whole component, so every method needs the whole list.
#[must_use]
pub fn implied_capabilities(manifest: &Manifest) -> Vec<Cap> {
    let requests = &manifest.requests;
    let read = !requests.read.is_empty() || !requests.write.is_empty();
    let write = !requests.write.is_empty();
    let connect = !requests.connect.is_empty();
    Cap::ALL
        .iter()
        .copied()
        .filter(|cap| match cap {
            Cap::FsRead => read,
            Cap::FsWrite => write,
            Cap::NetConnect => connect,
            _ => false,
        })
        .collect()
}

/// One method's parameter types and its return type, `None` for `void`.
struct Types {
    params: Vec<NovisType>,
    returns: Option<NovisType>,
}

/// The type `text` writes in `manifest`, or `None` when it is outside the table.
fn typed(manifest: &Manifest, text: &str) -> Option<NovisType> {
    manifest.novis_type(text).ok()
}

/// `value` as a constant of the type `ty`, or `None` when it is not one or has no constant form.
fn const_value(ty: &NovisType, value: &serde_json::Value) -> Option<ConstArg> {
    match ty {
        NovisType::Optional(_) if value.is_null() => Some(ConstArg::Null),
        NovisType::Optional(inner) => const_value(inner, value),
        NovisType::Bool => value.as_bool().map(ConstArg::Bool),
        NovisType::Int => value.as_i64().map(ConstArg::Int),
        NovisType::Uint => value.as_u64().map(ConstArg::Uint),
        NovisType::Float => value.as_f64().map(ConstArg::Float),
        NovisType::String => value.as_str().map(|text| ConstArg::Str(text.to_owned())),
        _ => None,
    }
}

/// One manifest method as the checker's own signature.
fn method_sig(
    manifest: &Manifest,
    method: &Method,
    types: &Types,
    interner: &mut TypeInterner,
) -> MethodSig {
    let count = method.params.len();
    let returns = match &types.returns {
        Some(ty) => lower(manifest, ty, interner),
        None => interner.void(),
    };
    let tainted = tainted_output(returns, interner);
    MethodSig {
        params: types
            .params
            .iter()
            .map(|ty| lower(manifest, ty, interner))
            .collect(),
        returns_static: false,
        return_binds_static: false,
        param_names: method
            .params
            .iter()
            .map(|param| param.name.clone())
            .collect(),
        param_quals: method
            .params
            .iter()
            .map(|param| {
                Some(if param.sink {
                    Qual::Sink
                } else {
                    Qual::Contagious
                })
            })
            .collect(),
        inout: vec![false; count].into(),
        covariant: std::sync::Arc::default(),
        variadic: false,
        defaults: method
            .params
            .iter()
            .zip(&types.params)
            .map(|(param, ty)| {
                param
                    .default
                    .as_ref()
                    .and_then(|value| const_value(ty, value))
            })
            .collect(),
        return_ty: if manifest.is_source(method) {
            tainted
        } else {
            returns
        },
        core_class: None,
        rare: RareSig {
            // A `Core\Uri` beside the text has no `tainted` form, so the result cannot carry the
            // mark and the argument is refused.
            contagious_return: (tainted != returns
                && !types.returns.as_ref().is_some_and(NovisType::has_uri))
            .then_some(tainted),
            ..RareSig::default()
        }
        .boxed(),
        // An extension declares one class of `static` methods and nothing else
        // (`rule:classes/no-free-functions-or-constants`).
        is_static: true,
        interface_private: false,
        visibility: nvs_syntax::ast::Visibility::Public,
        // The export behind a trampoline is code, so a call never looks for an override.
        has_body: true,
        generator: false,
        param_text: vec![ParamText::Plain; count].into(),
    }
}

/// One type `manifest` writes into an interned one.
fn lower(manifest: &Manifest, ty: &NovisType, interner: &mut TypeInterner) -> TypeId {
    match ty {
        NovisType::Bool => interner.bool_ty(),
        NovisType::Int => interner.int(),
        NovisType::Uint => interner.uint(),
        NovisType::Float => interner.float(),
        NovisType::String => interner.string(),
        NovisType::Bytes => interner.bytes(),
        NovisType::Mixed => interner.mixed(),
        NovisType::Source => match nvs_stdlib::registry::core_alias(r"Core\Bytes::Source") {
            Some(alias) => crate::core_lib::lower_core_alias(alias, interner),
            None => interner.mixed(),
        },
        NovisType::List(elem) | NovisType::Keyed(_, elem) => {
            let elem = lower(manifest, elem, interner);
            interner.array(elem)
        }
        NovisType::Optional(inner) => {
            let inner = lower(manifest, inner, interner);
            let null = interner.null();
            interner.make_union([inner, null])
        }
        NovisType::Shape(fields) => lower_shape(manifest, fields, interner),
        NovisType::Union { cases, .. } => {
            let shapes: Vec<TypeId> = cases
                .iter()
                .map(|(_, fields)| lower_shape(manifest, fields, interner))
                .collect();
            interner.make_union(shapes)
        }
        NovisType::Core(core) => interner.class(QName::parse(core.class)),
        NovisType::Enum { name, .. } => {
            interner.enum_(enum_named(manifest, name), EnumBacking::Int)
        }
        NovisType::Resource(name) => interner.class(declared_name(manifest, name)),
    }
}

/// The shape of `fields`.
fn lower_shape(manifest: &Manifest, fields: &[Field], interner: &mut TypeInterner) -> TypeId {
    let fields = fields
        .iter()
        .map(|(name, optional, ty)| ShapeField {
            name: name.clone(),
            ty: lower(manifest, ty, interner),
            required: !optional,
        })
        .collect();
    interner.shape(fields)
}

/// `returns` with `tainted` set on every `string` and `bytes` in it, the fields
/// of a shape included: a `"source": true` method's return type, and the
/// [`RareSig::contagious_return`] of every loaded extension's method whose result has text in it.
///
/// [`crate::expr::quals::tainted_result`] stops at a shape's fields, because
/// the fields of a value that already exists are qualified where they are
/// written. An extension's result is a new value the call builds, so every
/// field of it is the extension's output, and a shape's field types are
/// invariant ([`crate::expr::assign::shape_satisfied`]): a result typed
/// `{ name: string }` could not be returned at `{ name: tainted string }`. So a
/// `tainted` argument makes every field `tainted`, and a method returning
/// `array<{ level: int, text: string }>` admits one
/// (`rule:security/extension-contagion`).
fn tainted_output(returns: TypeId, interner: &mut TypeInterner) -> TypeId {
    match interner.get(returns).clone() {
        Ty::Shape(fields) => {
            let fields = fields
                .iter()
                .map(|field| ShapeField {
                    ty: tainted_output(field.ty, interner),
                    ..field.clone()
                })
                .collect();
            interner.shape(fields)
        }
        Ty::Array(elem, key) => {
            let elem = tainted_output(elem, interner);
            interner.array_keyed(elem, key)
        }
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|&member| tainted_output(member, interner))
                .collect();
            interner.make_union(members)
        }
        _ => crate::expr::quals::tainted_result(returns, interner),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No other test of this crate loads a built-in manifest, so the process's [`BuiltIns`]
    /// are this set's.
    #[test]
    fn two_checks_of_one_built_in_set_share_its_classes() {
        let path = nvs_repo::path("tests/conformance/ext/fixtures/ledger/manifest.json");
        let bytes = std::fs::read(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        let mut manifest = Manifest::parse(&bytes).expect("the fixture's manifest reads");
        manifest.builtin = Some("ledger".to_owned());
        let qname = QName::parse(&manifest.class);
        let set = vec![Arc::new(manifest)];
        let (mut first, mut second) = (TypeInterner::new(), TypeInterner::new());
        let one = crate::signatures::seeded(&set, &mut first);
        let two = crate::signatures::seeded(&set, &mut second);
        let (one, two) = (
            one.get(&qname).expect("the first table has the class"),
            two.get(&qname).expect("the second table has the class"),
        );
        assert!(one.engine.is_some(), "the class is the component's engine");
        assert!(!one.methods.is_empty(), "the class has its methods");
        assert!(
            std::ptr::eq(one, two),
            "both tables share one signature of the class"
        );
    }
}
