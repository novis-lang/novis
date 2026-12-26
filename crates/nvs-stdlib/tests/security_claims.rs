//! `rule:security/a-claim-lists-its-paths` for the tables that only Rust can read: each classified
//! parameter of the registry and each row of the capability tables has a row in
//! `data/security-claims.json`, and each such row names something the registry has.
//!
//! `bun nv security-claims --check` holds the register's other tables, which it reads from text.
//! The registry is not one of them, because functions and macros build many of its members. A new
//! table here is added to `REGISTRY_TABLES` in `tools/nv/cmd/security-claims.ts`.

use std::collections::BTreeSet;

use nvs_stdlib::registry::{
    CAPABILITIES, CLASSES, CONSTRUCT_CAPABILITIES, CONSTRUCTORS, CoreMethod, CoreTy, INTERFACES,
    NEEDS_NONE, Qual,
};

/// The claim a tainted or secret value breaks.
const QUALIFIERS: &str = "Qualifier bypass";
/// The claim a member without its grant breaks.
const CAPABILITY: &str = "Extension sandbox or capability escape";

/// Adds each mark `ty` has, at any depth, as `<at>: <mark>`. A field of an options bag or a shape
/// is `<at>.<field>`. `Contagious` is left out: such an argument's mark is on the result, which
/// `taint_signatures.rs` holds for every member.
fn marks(ty: &CoreTy, at: &str, out: &mut BTreeSet<String>) {
    let mut add = |qual: Qual| {
        let mark = match qual {
            Qual::Contagious => return,
            Qual::Sink => "sink",
            Qual::Neutral => "neutral",
            Qual::Launder => "launder",
            Qual::Reveal => "reveal",
        };
        out.insert(format!("{at}: {mark}"));
    };
    match ty {
        CoreTy::Text(qual)
        | CoreTy::Path(qual)
        | CoreTy::Program(qual)
        | CoreTy::ClassName(qual)
        | CoreTy::Blob(qual)
        | CoreTy::SecretBlob(qual)
        | CoreTy::SecretText(qual) => add(*qual),
        CoreTy::StringHoles(key, qual) => {
            add(*qual);
            marks(key, at, out);
        }
        CoreTy::Entry => add(Qual::Sink),
        CoreTy::Array(inner)
        | CoreTy::PropertyPath(inner)
        | CoreTy::Bounded(_, inner)
        | CoreTy::WrittenReturning(_, inner)
        | CoreTy::Nullable(inner)
        | CoreTy::Iterated(inner)
        | CoreTy::Variadic(inner)
        | CoreTy::Alias(_, inner)
        | CoreTy::Dispatched(inner)
        | CoreTy::Keys(_, inner) => marks(inner, at, out),
        CoreTy::Union(arms) | CoreTy::InstanceAt(_, arms) => {
            for arm in *arms {
                marks(arm, at, out);
            }
        }
        CoreTy::CallableSig(params, ret) => {
            for param in *params {
                marks(param, at, out);
            }
            marks(ret, at, out);
        }
        CoreTy::Options(options) => {
            for option in *options {
                marks(&option.ty, &format!("{at}.{}", option.name), out);
            }
        }
        CoreTy::Shape(arms) => {
            for field in arms.iter().flat_map(|fields| fields.iter()) {
                marks(&field.ty, &format!("{at}.{}", field.name), out);
            }
        }
        _ => {}
    }
}

/// The paths of the table `parameters`: `<class>::<member> <parameter>: <mark>`.
fn parameters() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut member = |class: &str, method: &CoreMethod| {
        for (index, ty) in method.params.iter().enumerate() {
            let name = method.names.get(index).copied().unwrap_or("options");
            marks(ty, &format!("{class}::{} {name}", method.name), &mut out);
        }
    };
    for class in CLASSES {
        class
            .members()
            .for_each(|method| member(class.name, method));
    }
    for interface in INTERFACES {
        interface
            .members()
            .for_each(|method| member(interface.name, method));
    }
    for (class, method) in CONSTRUCTORS {
        member(class, method);
    }
    out
}

/// The paths of the table `capabilities`: `<class>::<member>: <capability>`, or `none`.
fn capabilities() -> BTreeSet<String> {
    CAPABILITIES
        .iter()
        .map(|(class, member, cap)| {
            format!(
                "{class}::{member}: {}",
                cap.map_or("none", |cap| cap.name())
            )
        })
        .collect()
}

/// The paths of the table `constructs`: `<construct>: <capability>`, or `none`.
fn constructs() -> BTreeSet<String> {
    CONSTRUCT_CAPABILITIES
        .iter()
        .map(|(construct, cap)| format!("{construct}: {}", cap.map_or("none", |cap| cap.name())))
        .collect()
}

/// The paths of the table `needs-none`: each class that reaches no door.
fn needs_none() -> BTreeSet<String> {
    NEEDS_NONE
        .iter()
        .map(|(class, _)| (*class).into())
        .collect()
}

#[test]
fn every_path_of_the_registry_has_a_row_in_the_register_of_security_claims() {
    let text = std::fs::read_to_string(nvs_repo::path("data/security-claims.json"))
        .expect("the register is in the tree");
    let register: serde_json::Value = serde_json::from_str(&text).expect("the register is JSON");
    let rows = register["rows"].as_array().expect("the register has rows");

    let mut missing = Vec::new();
    let mut gone = Vec::new();
    for (table, claim, owed) in [
        ("parameters", QUALIFIERS, parameters()),
        ("capabilities", CAPABILITY, capabilities()),
        ("constructs", CAPABILITY, constructs()),
        ("needs-none", CAPABILITY, needs_none()),
    ] {
        assert!(!owed.is_empty(), "the table `{table}` is empty");
        let has: BTreeSet<String> = rows
            .iter()
            .filter(|row| row["table"] == table)
            .filter_map(|row| row["path"].as_str().map(str::to_owned))
            .collect();
        for path in owed.difference(&has) {
            missing.push(
                serde_json::json!({
                    "claim": claim, "table": table, "path": path, "state": "unexamined",
                })
                .to_string(),
            );
        }
        gone.extend(has.difference(&owed).map(|path| format!("{table}: {path}")));
    }
    assert!(
        missing.is_empty() && gone.is_empty(),
        "`data/security-claims.json` and the registry disagree.\n\
         Add each of these {} rows, then run `bun nv security-claims --write` to put them in order:\n{}\n\
         Delete each of these {} rows, which name nothing the registry has:\n{}",
        missing.len(),
        missing.join(",\n"),
        gone.len(),
        gone.join("\n"),
    );
}

/// The checker lets a function with a `secret` result into a positional `callable` parameter of a
/// `Core` member (`named_callable` in `nvs_types`), because each such member reads which method it
/// names and never calls it. Read a new member before its class is added here.
#[test]
fn a_positional_callable_names_a_method_and_is_never_called() {
    let mut classes = BTreeSet::new();
    for class in CLASSES {
        for method in class.methods.iter().chain(class.instance) {
            if method
                .params
                .iter()
                .any(|ty| matches!(ty, CoreTy::Callable))
            {
                classes.insert(class.name);
            }
        }
    }
    let known = [r"Core\Attributes", r"Core\Router", r"Core\Router\Match"];
    assert_eq!(classes, BTreeSet::from(known));
}
