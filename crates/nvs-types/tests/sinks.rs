//! `rule:security/sink-predicate` for every `Core` parameter marked [`Qual::Sink`]: a `tainted`
//! value and a `secret` value do not compile there, and a plain value does.
//!
//! The programs are made from the registry, so a sink added later is tested with no edit here. A
//! sink whose type [`forms`] cannot write fails the test. `data/security-claims.json` names the test
//! as the guard of each `sink` row.
//!
//! Every other argument of a call is a `mixed` value, which many parameters refuse. Such an error is
//! on that argument. The test reads only the errors on the sink's own argument, and the program with
//! a plain value must have none there.

mod common;

use std::collections::BTreeSet;

use common::check_src_table_allowing_errors;
use nvs_diagnostics::{LabelStyle, Severity};
use nvs_stdlib::registry::{CLASSES, CONSTRUCTORS, CoreMethod, CoreTy, INTERFACES, Qual};

/// One way to write a value at a sink.
#[derive(Clone)]
struct Form {
    /// The sink inside the parameter: empty, or `.<field>` for a field of a bag or a shape.
    field: String,
    /// The type of `$probe`, with `{Q}` where a qualifier goes.
    ty: String,
    /// The argument, which contains `$probe` once.
    arg: String,
    /// The parameter is `secret`, so a `secret` value is allowed.
    takes_secret: bool,
}

/// Every way to write a value at each sink in `ty`.
fn forms(ty: &CoreTy) -> Vec<Form> {
    let leaf = |base: &str, takes_secret: bool| {
        vec![Form {
            field: String::new(),
            ty: format!("{{Q}}{base}"),
            arg: "$probe".into(),
            takes_secret,
        }]
    };
    match ty {
        CoreTy::Text(Qual::Sink)
        | CoreTy::Path(Qual::Sink)
        | CoreTy::Program(Qual::Sink)
        | CoreTy::ClassName(Qual::Sink)
        | CoreTy::StringHoles(_, Qual::Sink)
        | CoreTy::Entry => leaf("string", false),
        CoreTy::Blob(Qual::Sink) => leaf("bytes", false),
        CoreTy::SecretText(Qual::Sink) => leaf("string", true),
        CoreTy::SecretBlob(Qual::Sink) => leaf("bytes", true),
        // A list from a variable, one written at the call, and a key written there, which is the
        // name of a header or of an environment variable.
        CoreTy::Array(inner) | CoreTy::Iterated(inner) => forms(inner)
            .into_iter()
            .flat_map(|form| {
                let variable = (form.arg == "$probe").then(|| Form {
                    ty: format!("array<{}>", form.ty),
                    ..form.clone()
                });
                let key = (form.ty == "{Q}string").then(|| Form {
                    arg: "[$probe => \"x\"]".into(),
                    takes_secret: false,
                    ..form.clone()
                });
                let written = Form {
                    arg: format!("[{}]", form.arg),
                    ..form
                };
                variable.into_iter().chain(key).chain([written])
            })
            .collect(),
        CoreTy::Bounded(_, inner)
        | CoreTy::Nullable(inner)
        | CoreTy::Variadic(inner)
        | CoreTy::Alias(_, inner)
        | CoreTy::Dispatched(inner)
        | CoreTy::Keys(_, inner) => forms(inner),
        CoreTy::Union(arms) => arms.iter().flat_map(forms).collect(),
        CoreTy::Options(options) => options
            .iter()
            .flat_map(|option| in_field(option.name, &option.ty))
            .collect(),
        CoreTy::Shape(arms) => arms
            .iter()
            .flat_map(|fields| fields.iter())
            .flat_map(|field| in_field(field.name, &field.ty))
            .collect(),
        _ => Vec::new(),
    }
}

/// [`forms`] of `ty`, each written as the field `name` of an object.
fn in_field(name: &str, ty: &CoreTy) -> Vec<Form> {
    forms(ty)
        .into_iter()
        .map(|form| Form {
            field: format!(".{name}{}", form.field),
            arg: format!("{{ {name}: {} }}", form.arg),
            ..form
        })
        .collect()
}

/// How a call reaches its member.
#[derive(Clone, Copy)]
enum Reach {
    Static,
    Instance,
    New,
}

/// One parameter with the member it is on.
struct Slot {
    class: &'static str,
    method: &'static CoreMethod,
    index: usize,
    reach: Reach,
}

impl Slot {
    /// The parameter's name, as a call and the register write it.
    fn name(&self) -> &'static str {
        self.method
            .names
            .get(self.index)
            .copied()
            .unwrap_or("options")
    }

    /// The program that passes `form` with the qualifier `qual`, by position or by name.
    fn program(&self, form: &Form, qual: &str, by_name: bool) -> String {
        let class = self.class;
        let mut args = vec!["$other".to_owned(); self.index];
        args.push(if by_name {
            format!("{}: {}", self.name(), form.arg)
        } else {
            form.arg.clone()
        });
        let args = args.join(", ");
        let member = self.method.name;
        let (receiver, call) = match self.reach {
            Reach::Static => (String::new(), format!("{class}::{member}({args})")),
            Reach::Instance => (
                format!("{class} $receiver, "),
                format!("$receiver->{member}({args})"),
            ),
            Reach::New => (String::new(), format!("new {class}({args})")),
        };
        let ty = form.ty.replace("{Q}", qual);
        format!(
            "<?nvs\nclass Fixture {{\n  static function m({receiver}mixed $other, {ty} $probe): void \
             {{\n    {call};\n  }}\n}}\n"
        )
    }
}

/// Every parameter of every member of the registry.
fn slots() -> Vec<Slot> {
    let mut out = Vec::new();
    let mut add = |class, method: &'static CoreMethod, reach| {
        for index in 0..method.params.len() {
            out.push(Slot {
                class,
                method,
                index,
                reach,
            });
        }
    };
    for class in CLASSES {
        for method in class.methods {
            add(class.name, method, Reach::Static);
        }
        for method in class.instance {
            add(class.name, method, Reach::Instance);
        }
    }
    for interface in INTERFACES {
        for method in interface.members() {
            add(interface.name, method, Reach::Instance);
        }
    }
    for (class, method) in CONSTRUCTORS {
        add(class, method, Reach::New);
    }
    out
}

/// The errors of `src` whose primary label is on `$probe` or on the list around it.
fn errors_at_probe(src: &str) -> Vec<String> {
    let mut from = src.rfind("$probe").expect("the program uses its value");
    let mut to = from + "$probe".len();
    if src[..from].ends_with('[') && src[to..].starts_with(']') {
        from -= 1;
        to += 1;
    }
    let (diags, _) = check_src_table_allowing_errors(src);
    diags
        .iter()
        .filter(|diag| diag.severity == Severity::Error)
        .filter(|diag| {
            diag.labels.iter().any(|label| {
                label.style == LabelStyle::Primary
                    && from <= label.span.start as usize
                    && label.span.end as usize <= to
            })
        })
        .map(|diag| {
            let labels: Vec<&str> = diag.labels.iter().map(|l| l.message.as_str()).collect();
            format!("{}: {}", diag.message, labels.join("; "))
        })
        .collect()
}

#[test]
fn every_sink_refuses_a_tainted_and_a_secret_value_and_takes_a_plain_one() {
    let mut failures = Vec::new();
    let mut tested = BTreeSet::new();
    for slot in slots() {
        for form in forms(&slot.method.params[slot.index]) {
            let path = format!(
                "{}::{} {}{}",
                slot.class,
                slot.method.name,
                slot.name(),
                form.field
            );
            for by_name in [false, true] {
                let plain = slot.program(&form, "", by_name);
                let errors = errors_at_probe(&plain);
                if !errors.is_empty() {
                    failures.push(format!("{path}: a plain value has {errors:?}\n{plain}"));
                }
                for (qual, refused) in [("tainted ", true), ("secret ", !form.takes_secret)] {
                    let src = slot.program(&form, qual, by_name);
                    let errors = errors_at_probe(&src);
                    let named = errors.iter().any(|error| error.contains(qual.trim_end()));
                    if named != refused {
                        failures.push(format!(
                            "{path}: a {qual}value is {} here, and its errors are {errors:?}\n{src}",
                            if refused { "not refused" } else { "refused" },
                        ));
                    }
                }
            }
            tested.insert(path);
        }
    }
    assert!(
        failures.is_empty(),
        "{} of the programs are wrong:\n{}",
        failures.len(),
        failures.join("\n")
    );

    let text = std::fs::read_to_string(nvs_repo::path("data/security-claims.json"))
        .expect("the register is in the tree");
    let register: serde_json::Value = serde_json::from_str(&text).expect("the register is JSON");
    let rows: BTreeSet<String> = register["rows"]
        .as_array()
        .expect("the register has rows")
        .iter()
        .filter_map(|row| row["path"].as_str()?.strip_suffix(": sink"))
        .map(str::to_owned)
        .collect();
    let untested: Vec<&String> = rows.difference(&tested).collect();
    let unlisted: Vec<&String> = tested.difference(&rows).collect();
    assert!(
        untested.is_empty() && unlisted.is_empty(),
        "sinks with no program, whose type `forms` cannot write: {untested:?}\n\
         sinks with no row in the register: {unlisted:?}"
    );
}
