//! The callables of a generated program: anonymous functions with an expression
//! or a block as the body, method references, functions that take and return
//! callables, `bind`, `bindTo` and `call`, and callbacks of `Core` members.
//!
//! `KFns` has the methods a reference names, and `KBox` is the object an
//! anonymous function has as its `$this`. A value of a callable type is printed
//! as the result of one call of it.
//!
//! **Every call ends.** A callable may capture another one, so a chain of them
//! can get longer in a loop. Each body that may call one therefore starts with
//! `KFns::spent()`, which counts these calls and ends each one early past
//! [`CALLS`]. That also bounds how deep they nest, and no program reaches the
//! end of its stack. A print gives its calls back (`KFns::show`), so printing
//! the variables in scope uses up nothing.
//!
//! **A form without that check reads no callable.** A new form that captures one
//! starts with the check.

use std::cell::Cell;
use std::fmt::Write as _;

use super::{Added, Family, Function, Mode, Param, Program, Ty, Var};

/// How many calls of checked bodies one program makes before each further one
/// returns at once. A chain of this many fits the stack of a debug build.
const CALLS: usize = 64;

/// How deep an expression of a statement goes.
const DEPTH: usize = 2;

static STEP: Added = Added {
    name: "callable(int): int",
    constant: "KFns::inc",
    elem: None,
    shown: "KFns::showStep(@)",
    grows: false,
};

static EDIT: Added = Added {
    name: "callable(string): string",
    constant: "KFns::twice",
    elem: None,
    shown: "KFns::showEdit(@)",
    grows: true,
};

static MAKE: Added = Added {
    name: "callable(): string",
    constant: "KFns::blank",
    elem: None,
    shown: "KFns::show(@)",
    grows: true,
};

static LISTS: Added = Added {
    name: "callable(array<int>): array<int>",
    constant: "KFns::flip",
    elem: None,
    shown: "KFns::showLists(@)",
    grows: true,
};

/// A callable whose type names no signature. Each one takes and returns an
/// `int`, so a call of it has one conversion that always works.
static ANY: Added = Added {
    name: "callable",
    constant: "KFns::any(KFns::inc)",
    elem: None,
    shown: "KFns::showAny(@)",
    grows: false,
};

static EDITS: Added = Added {
    name: "array<callable(string): string>",
    constant: "KFns::edits([\"k\" => KFns::twice])",
    elem: Some(Ty::Added(&EDIT)),
    shown: "KFns::showEdits(@)",
    grows: true,
};

static BOX: Added = Added {
    name: "KBox",
    constant: "(new KBox(\"b\"))",
    elem: None,
    shown: "KBox::show(@)",
    grows: true,
};

/// The callables of one program.
#[derive(Default)]
pub(super) struct Callables {
    /// The method of `KFns` with a drawn body, from a `string` to a `string`.
    edited: Option<String>,
    /// The method of `KBox` with a drawn body.
    boxed: Option<Function>,
    /// Whether `KFns::maker` is written. Its own body does not call it.
    maker: bool,
    /// Whether a drawn block is being written. Its statements draw no further
    /// one, so a program stays short.
    inside: Cell<bool>,
}

/// The parameters and the result of the callable types with a signature.
fn signature_of(ty: Ty) -> Option<(&'static [Ty], Ty)> {
    if ty == Ty::Added(&STEP) {
        Some((&[Ty::Int], Ty::Int))
    } else if ty == Ty::Added(&EDIT) {
        Some((&[Ty::Str], Ty::Str))
    } else if ty == Ty::Added(&MAKE) {
        Some((&[], Ty::Str))
    } else if ty == Ty::Added(&LISTS) {
        Some((&[Ty::Ints], Ty::Ints))
    } else {
        None
    }
}

/// `value`, an expression of a callable type, as the callee of a call. A
/// property needs parentheses, because `$a->b()` calls a method.
fn callee(value: String) -> String {
    let variable = value
        .strip_prefix('$')
        .is_some_and(|name| name.bytes().all(|byte| byte.is_ascii_alphanumeric()));
    if variable || value.ends_with(')') {
        value
    } else {
        format!("({value})")
    }
}

/// New parameters of the types `params`, and their text in a parameter list.
fn parameters(program: &mut Program<'_>, params: &[Ty]) -> (Vec<Var>, String) {
    let vars: Vec<Var> = params
        .iter()
        .map(|&ty| Var {
            name: program.fresh("$v"),
            ty,
            writable: false,
        })
        .collect();
    let list: Vec<String> = vars
        .iter()
        .map(|var| format!("{} {}", var.ty.name(), var.name))
        .collect();
    let list = list.join(", ");
    (vars, list)
}

/// An anonymous function whose body is one drawn expression, without
/// parentheses. Its body starts with the check of the header.
fn arrow(program: &mut Program<'_>, params: &[Ty], returns: Ty, depth: usize) -> String {
    let (vars, list) = parameters(program, params);
    let body = inside_arrow(program, &vars, |program| program.expr(returns, depth));
    format!(
        "fn({list}): {} => KFns::spent() ? {} : {body}",
        returns.name(),
        returns.constant()
    )
}

/// What `write` gives with `vars` in scope, in the body of an anonymous function
/// that writes no variable.
fn inside_arrow(
    program: &mut Program<'_>,
    vars: &[Var],
    write: impl FnOnce(&mut Program<'_>) -> String,
) -> String {
    let scope = program.vars.len();
    program.vars.extend_from_slice(vars);
    program.closures += 1;
    let body = write(program);
    program.closures -= 1;
    program.vars.truncate(scope);
    body
}

/// An expression of the class `KBox`.
fn boxed(program: &mut Program<'_>, depth: usize) -> String {
    program.expr(Ty::Added(&BOX), depth)
}

impl Callables {
    /// An anonymous function whose body is a drawn block, without parentheses,
    /// or an [`arrow`] inside another such block.
    fn block(&self, program: &mut Program<'_>, params: &[Ty], returns: Option<Ty>) -> String {
        if self.inside.replace(true) {
            return arrow(program, params, returns.unwrap_or(Ty::Int), 1);
        }
        let (vars, list) = parameters(program, params);
        let statements = 1 + program.draw.pick(2);
        let body = program.closure_body(&vars, returns, statements, true);
        self.inside.set(false);
        let early = returns.map_or_else(String::new, |ty| format!(" {}", ty.constant()));
        let body = body.replacen(
            "{\n",
            &format!("{{\nif (KFns::spent()) {{ return{early}; }}\n"),
            1,
        );
        format!("fn({list}): {} => {body}", returns.map_or("void", Ty::name))
    }

    /// An expression of a callable type with a signature.
    fn callable(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        let (params, returns) = signature_of(ty)?;
        let text = match program.draw.pick(9) {
            0 => self.reference(program, ty, depth),
            // A small body that captures one value and calls nothing.
            1 | 2 => {
                let (vars, list) = parameters(program, params);
                let body = inside_arrow(program, &vars, |program| {
                    let captured = program.leaf(returns);
                    match (returns, vars.first()) {
                        (Ty::Int, Some(var)) => format!("({} ^ {captured})", var.name),
                        (Ty::Str, Some(var)) => format!("{} . {captured}", var.name),
                        (_, Some(var)) => format!("Core\\Arr::appendAll({}, {captured})", var.name),
                        (_, None) => captured,
                    }
                });
                format!("(fn({list}): {} => {body})", returns.name())
            }
            3 | 4 => format!("({})", arrow(program, params, returns, depth)),
            5 | 6 => format!("({})", self.block(program, params, Some(returns))),
            _ => self.made(program, ty, depth),
        };
        Some(text)
    }

    /// A method reference of the callable type `ty`.
    fn reference(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> String {
        if ty != Ty::Added(&EDIT) {
            return ty.constant().to_owned();
        }
        match program.draw.pick(5) {
            0 => ty.constant().to_owned(),
            1 => "Core\\Str::upper".to_owned(),
            2 => match &self.edited {
                Some(name) => format!("KFns::{name}"),
                None => "KFns::refuse".to_owned(),
            },
            // The reference has the last use of a new object.
            _ => format!("{}->join(...)", boxed(program, depth)),
        }
    }

    /// A callable that a call returned, or one out of a static property.
    fn made(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> String {
        if ty == Ty::Added(&MAKE) {
            let object = boxed(program, depth);
            if program.draw.pick(2) == 0 {
                return format!("{object}->reader()");
            }
            let of = callee(program.expr(ty, depth));
            let member = program.draw.one(&["bindTo", "bind"]);
            return format!("{of}->{member}({object})");
        }
        if ty == Ty::Added(&STEP) {
            return format!("{}->sized()", boxed(program, depth));
        }
        if ty == Ty::Added(&EDIT) {
            if self.maker && program.draw.pick(2) == 0 {
                let text = program.expr(Ty::Str, depth);
                return format!("KFns::maker({text})");
            }
            return "(KFns::$kept ?? KFns::twice)".to_owned();
        }
        ty.constant().to_owned()
    }

    fn int(program: &mut Program<'_>, depth: usize) -> String {
        match program.draw.pick(7) {
            0 | 1 => {
                let of = callee(program.expr(Ty::Added(&STEP), depth));
                let value = program.expr(Ty::Int, depth);
                format!("{of}({value})")
            }
            2 => {
                let of = callee(program.expr(Ty::Added(&ANY), depth));
                let value = program.expr(Ty::Int, depth);
                format!("({of}({value}) as int)")
            }
            3 => {
                let of = callee(program.expr(Ty::Added(&STEP), depth));
                let object = boxed(program, depth);
                let value = program.expr(Ty::Int, depth);
                format!("({of}->call({object}, {value}) as int)")
            }
            4 => {
                let array = program.expr(Ty::Strs, depth);
                let callback = arrow(program, &[Ty::Int, Ty::Str], Ty::Int, depth);
                let first = program.expr(Ty::Int, depth);
                format!("Core\\Arr::reduce({array}, {callback}, {first})")
            }
            5 => {
                // The function calls itself by its own name, at most four times.
                let name = program.fresh("self");
                let var = program.fresh("$v");
                let start = program.expr(Ty::Int, depth);
                format!(
                    "(fn {name}(int {var}): int => {var} <= 0 ? 1 : ({var} ^ {name}(({var} % 5) - 1)))({start})"
                )
            }
            // Called where it is written.
            _ => {
                let of = arrow(program, &[Ty::Int, Ty::Str], Ty::Int, depth);
                let one = program.expr(Ty::Int, depth);
                let two = program.expr(Ty::Str, depth);
                format!("({of})({one}, {two})")
            }
        }
    }

    fn str(program: &mut Program<'_>, depth: usize) -> String {
        let edit = Ty::Added(&EDIT);
        match program.draw.pick(10) {
            0 | 1 => {
                let of = callee(program.expr(edit, depth));
                let value = program.expr(Ty::Str, depth);
                format!("{of}({value})")
            }
            // The argument replaces the variable the callee was read from.
            2 | 3 => {
                let Some(var) = program.target(edit) else {
                    return "(KFns::$kept ?? KFns::twice)(\"q\")".to_owned();
                };
                let value = program.expr(edit, depth);
                let of = callee(var.name.clone());
                format!("{of}(KFns::showEdit({} = {value}))", var.name)
            }
            4 => {
                let of = callee(program.expr(Ty::Added(&MAKE), depth));
                format!("{of}()")
            }
            5 => {
                let object = boxed(program, depth);
                let value = program.expr(Ty::Str, depth);
                format!("({object}->hook)({value})")
            }
            6 => {
                // The parameter of `with` is a `callable(static)`.
                let (object, class) = if program.draw.pick(2) == 0 {
                    (boxed(program, depth), "KBox")
                } else {
                    let text = program.expr(Ty::Str, depth);
                    (format!("(new KSub({text}))"), "KSub")
                };
                let var = program.fresh("$v");
                let text = Var {
                    name: format!("{var}->text"),
                    ty: Ty::Str,
                    writable: false,
                };
                let body = inside_arrow(program, &[text], |program| program.expr(Ty::Str, depth));
                format!(
                    "{object}->with(fn({class} {var}): string => KFns::spent() ? \"r\" : {body})"
                )
            }
            7 => {
                let array = program.expr(Ty::Ints, depth);
                let callback = arrow(program, &[Ty::Str, Ty::Int, Ty::Str], Ty::Str, depth);
                let first = program.expr(Ty::Str, depth);
                format!("Core\\Arr::reduce({array}, {callback}, {first})")
            }
            8 => {
                let subject = program.expr(Ty::Str, depth);
                let var = program.fresh("$v");
                let body = inside_arrow(program, &[], |program| program.expr(Ty::Str, depth));
                format!(
                    "Core\\Regex::replaceWith({subject}, \"[0-9]+\", fn(Core\\Regex\\Match {var}): string => {var}->text() . (KFns::spent() ? \"r\" : {body}))"
                )
            }
            _ => format!("{}->text", boxed(program, depth)),
        }
    }

    fn bool(program: &mut Program<'_>, depth: usize) -> String {
        match program.draw.pick(4) {
            0 | 1 => {
                let array = program.expr(Ty::Strs, depth);
                let callback = arrow(program, &[Ty::Str, Ty::Str], Ty::Bool, depth);
                let member = program.draw.one(&["any", "all"]);
                format!("Core\\Arr::{member}({array}, {callback})")
            }
            2 => {
                let of = callee(program.expr(Ty::Added(&MAKE), depth));
                let object = boxed(program, depth);
                format!("(({of}->call({object}) as string) == \"b\")")
            }
            _ => {
                let of = callee(program.expr(Ty::Added(&EDIT), depth));
                let one = program.expr(Ty::Str, depth);
                let two = program.expr(Ty::Str, depth);
                format!("({of}({one}) == {two})")
            }
        }
    }

    /// `Core\Arr` members with a callback, over an array of `ty`, which is
    /// `array<int>` or `array<string>`.
    fn array(program: &mut Program<'_>, ty: Ty, depth: usize) -> String {
        let (elem, own) = if ty == Ty::Ints {
            (Ty::Int, Ty::Added(&STEP))
        } else {
            (Ty::Str, Ty::Added(&EDIT))
        };
        let array = program.expr(ty, depth);
        match program.draw.pick(9) {
            // The callback is a value, and not written here.
            0 | 1 => {
                let callback = program.expr(own, depth);
                format!("Core\\Arr::map({array}, {callback})")
            }
            2 => {
                let callback = arrow(program, &[elem, Ty::Str], Ty::Str, depth);
                format!("Core\\Arr::mapKeys({array}, {callback})")
            }
            3 => {
                let callback = arrow(program, &[elem], Ty::Int, depth);
                format!("Core\\Arr::sort({array}, {{by: {callback}}})")
            }
            4 => {
                let one = program.fresh("$v");
                let two = program.fresh("$v");
                let of = elem.name();
                let body = if ty == Ty::Ints {
                    format!("{two} <=> {one}")
                } else {
                    format!("KFns::compare({one}, {two})")
                };
                format!(
                    "Core\\Arr::sort({array}, {{comparator: fn({of} {one}, {of} {two}): int => {body}, preserveKeys: true}})"
                )
            }
            5 => {
                let callback = arrow(program, &[elem, Ty::Str], Ty::Int, depth);
                format!("Core\\Arr::unique({array}, {{by: {callback}}})")
            }
            6 => {
                let other = program.expr(ty, depth);
                let callback = arrow(program, &[elem], Ty::Str, depth);
                let member = program.draw.one(&["difference", "intersection"]);
                format!("Core\\Arr::{member}({array}, {other}, {{by: {callback}}})")
            }
            7 => format!("Core\\Arr::sortByKey({array}, {{comparator: KFns::compare}})"),
            _ if ty == Ty::Ints => {
                let of = callee(program.expr(Ty::Added(&LISTS), depth));
                format!("{of}({array})")
            }
            _ => {
                let callback = arrow(program, &[elem, Ty::Str], Ty::Bool, depth);
                format!("Core\\Arr::filter({array}, {callback})")
            }
        }
    }

    /// An array of callables.
    fn list(&self, program: &mut Program<'_>, depth: usize) -> String {
        let edits = Ty::Added(&EDITS);
        match program.draw.pick(4) {
            0 | 1 => {
                let one = program.placed(Ty::Added(&EDIT), depth);
                let two = program.placed(Ty::Added(&EDIT), depth);
                format!("KFns::edits([\"k\" => {one}, {two}])")
            }
            // Each function captures the entry it was made for.
            2 => {
                let array = program.expr(Ty::Strs, depth);
                let (vars, list) = parameters(program, &[Ty::Str]);
                let inner = inside_arrow(program, &vars, |program| {
                    self.callable(program, Ty::Added(&EDIT), depth)
                        .unwrap_or_else(|| EDIT.constant.to_owned())
                });
                format!(
                    "Core\\Arr::map({array}, fn({list}): {} => {inner})",
                    EDIT.name
                )
            }
            _ => {
                let array = program.expr(edits, depth);
                format!("Core\\Arr::reverse({array})")
            }
        }
    }

    /// A function that captures a variable, which is then replaced or freed. The
    /// function has the last reference to the old value.
    fn captured(program: &mut Program<'_>) {
        let Some(var) = program.var(|var| {
            var.writable && var.is_local() && matches!(var.ty, Ty::Str | Ty::Strs | Ty::Ints)
        }) else {
            return program.local(Ty::Added(&EDIT), DEPTH);
        };
        let of = &var.name;
        let read = if var.ty == Ty::Str {
            of.clone()
        } else {
            format!("Core\\Json::encode({of})")
        };
        let name = program.fresh("$l");
        let param = program.fresh("$v");
        program.line(&format!(
            "{} {name} = fn(string {param}): string => {param} . {read};",
            EDIT.name
        ));
        if program.draw.pick(2) == 0 {
            program.line(&format!(
                "echo Lib::wipe{:?}(inout {of}), {name}(\"q\"), \"\\n\";",
                var.ty
            ));
        } else {
            let value = program.placed(var.ty, DEPTH);
            program.line(&format!("{of} = {value};"));
            program.cut(of, var.ty);
            program.line(&format!("echo {name}({read}), \"\\n\";"));
        }
        program.declare(&name, Ty::Added(&EDIT), true);
        program.cut(&name, Ty::Added(&EDIT));
    }

    /// A function in a static property that replaces that property while it runs
    /// and reads its captured value afterwards.
    fn replaces_itself(&self, program: &mut Program<'_>) {
        let captured = program.leaf(Ty::Str);
        let param = program.fresh("$v");
        let next = if program.draw.pick(2) == 0 {
            "null".to_owned()
        } else {
            inside_arrow(program, &[], |program| {
                self.callable(program, Ty::Added(&EDIT), 1)
                    .unwrap_or_else(|| "null".to_owned())
            })
        };
        let value = program.expr(Ty::Str, DEPTH);
        program.line(&format!(
            "KFns::$kept = fn(string {param}): string => {{\nKFns::$kept = {next};\n\
             return (Lib::fill(\"c\") as string) . {param} . {captured};\n}};\n\
             echo (KFns::$kept ?? KFns::twice)({value}), \"\\n\";\n\
             if (Lib::long(KFns::showEdit(KFns::$kept ?? KFns::twice))) {{ KFns::$kept = null; }}"
        ));
    }

    /// A callback that throws at one entry, so the member stops half done.
    fn throwing_callback(program: &mut Program<'_>) {
        let Some(var) = program.target(Ty::Strs) else {
            return;
        };
        let of = &var.name;
        let member = program.draw.pick(4);
        let returns = if member == 1 { Ty::Bool } else { Ty::Str };
        let (vars, list) = parameters(program, &[Ty::Str]);
        let value = vars[0].name.clone();
        let rest = inside_arrow(program, &vars, |program| program.expr(returns, 1));
        let refused = if returns == Ty::Bool {
            format!("(KFns::refuse({value}) == \"\")")
        } else {
            format!("KFns::refuse({value})")
        };
        let at = program.draw.one(&["\"s1\"", "\"a\"", "\"r\""]);
        let callback = format!(
            "fn({list}): {} => {value} == {at} ? {refused} : (KFns::spent() ? {} : {rest})",
            returns.name(),
            returns.constant()
        );
        let call = match member {
            0 => format!("map({of}, {callback})"),
            1 => format!("filter({of}, {callback})"),
            2 => format!("mapKeys({of}, {callback})"),
            _ => format!("sort({of}, {{by: {callback}}})"),
        };
        let error = program.fresh("$e");
        program.line(&format!(
            "try {{ {of} = Core\\Arr::{call}; }} catch (LogicError {error}) {{ echo {error}->message, \"\\n\"; }}\n\
             echo Core\\Json::encode({of}), \"\\n\";"
        ));
        program.cut(of, Ty::Strs);
    }

    /// A callback that frees or writes the static property its caller reads.
    fn changes_what_is_read(program: &mut Program<'_>) {
        let value = program.fresh("$v");
        let (body, freed) = if program.draw.pick(2) == 0 {
            (String::new(), "Lib::freeStrs()")
        } else {
            (
                format!("Store::$strs[] = {value} . \"+\"; "),
                "(Lib::fill(\"c\") as string)",
            )
        };
        let call = match program.draw.pick(4) {
            0 => format!(
                "map(Store::$strs, fn(string {value}): string => {{ {body}return {value} . {freed}; }})"
            ),
            1 => format!(
                "filter(Store::$strs, fn(string {value}): bool => {{ {body}return ({value} . {freed}) != \"\"; }})"
            ),
            2 => {
                let carry = program.fresh("$v");
                format!(
                    "reduce(Store::$strs, fn(string {carry}, string {value}): string => {{ {body}return {carry} . {value} . {freed}; }}, \"\")"
                )
            }
            _ => format!(
                "sort(Store::$strs, {{by: fn(string {value}): string => {{ {body}return {value} . {freed}; }}}})"
            ),
        };
        program.line(&format!(
            "echo Core\\Json::encode(Core\\Arr::{call}), \"\\n\";"
        ));
        program.cut("Store::$strs", Ty::Strs);
    }

    /// A loop over an array of callables, whose variable the body empties.
    fn called_in_a_loop(program: &mut Program<'_>, nested: usize) {
        let edits = Ty::Added(&EDITS);
        let source = program.target(edits);
        let array = match &source {
            Some(var) => var.name.clone(),
            None => program.expr(edits, DEPTH),
        };
        let name = program.fresh("$v");
        program.line(&format!("foreach ({array} as {} {name}) {{", EDIT.name));
        if let Some(var) = source {
            program.line(&format!("{} = [];", var.name));
        }
        program.line(&format!("echo {name}(\"q\"), \"\\n\";"));
        if nested > 0 {
            let scope = program.vars.len();
            program.declare(&name, Ty::Added(&EDIT), true);
            program.repeat(nested);
            program.vars.truncate(scope);
        }
        program.line("}");
    }

    /// `$f` becomes a function that calls the old `$f`.
    fn wrapped(program: &mut Program<'_>) {
        let edit = Ty::Added(&EDIT);
        let Some(var) = program.target(edit) else {
            return program.local(edit, DEPTH);
        };
        let param = program.fresh("$v");
        let of = callee(var.name.clone());
        let more = program.leaf(Ty::Str);
        program.line(&format!(
            "{} = fn(string {param}): string => KFns::spent() ? \"r\" : {of}({param}) . {more};",
            var.name
        ));
        program.cut(&var.name, edit);
    }
}

impl Family for Callables {
    fn declare(&mut self, program: &mut Program<'_>) -> String {
        let edited = Function {
            name: program.fresh("k"),
            params: vec![Param {
                name: program.fresh("p"),
                ty: Ty::Str,
                mode: Mode::Plain,
            }],
            returns: Ty::Str,
            recursive: false,
        };
        let edited_text = program.method(&edited, "public static", &[]);
        let boxed = program.signature("m");
        let own = [("$this->text", Ty::Str), ("$this->list", Ty::Ints)].map(|(name, ty)| Var {
            name: name.to_owned(),
            ty,
            writable: true,
        });
        let boxed_text = program.method(&boxed, "public", &own);
        self.edited = Some(edited.name);
        self.boxed = Some(boxed);

        // `maker` returns a function that captures its parameter.
        let outer = std::mem::take(&mut program.vars);
        program.declare("$s", Ty::Str, false);
        let made = self
            .callable(program, Ty::Added(&EDIT), DEPTH)
            .unwrap_or_else(|| EDIT.constant.to_owned());
        program.vars = outer;
        self.maker = true;

        for added in [&EDIT, &STEP, &MAKE, &LISTS, &ANY, &EDITS, &BOX] {
            program.add_type(added);
        }
        let mut text = format!(
            "\nfinal class KFns {{\n{FIXED}\
             \x20   public static function spent(): bool {{ KFns::$runs = KFns::$runs + 1; return KFns::$runs > {CALLS}; }}\n"
        );
        let _ = write!(
            text,
            "    public static function maker(string $s): {} {{ return {made}; }}\n{edited_text}}}\n\n{BOXES}{boxed_text}}}\n\n\
             final class KSub extends KBox {{}}\n",
            EDIT.name
        );
        text
    }

    fn statement(&self, program: &mut Program<'_>, nested: usize) {
        match program.draw.pick(12) {
            0 | 1 => Self::captured(program),
            2 => self.replaces_itself(program),
            3 => Self::throwing_callback(program),
            4 => Self::changes_what_is_read(program),
            5 => Self::called_in_a_loop(program, nested),
            6 => Self::wrapped(program),
            // A drawn block that is called twice.
            7 | 8 => {
                let of = self.block(program, &[Ty::Str], Some(Ty::Str));
                let name = program.fresh("$l");
                // Inside another block the text is an arrow with the same type.
                program.line(&format!(
                    "{} {name} = {of};\necho {name}(\"q\"), {name}(\"\"), \"\\n\";",
                    EDIT.name
                ));
                program.declare(&name, Ty::Added(&EDIT), true);
                program.cut(&name, Ty::Added(&EDIT));
            }
            9 if !self.inside.get() => {
                let of = self.block(program, &[], None);
                let name = program.fresh("$l");
                program.line(&format!("callable(): void {name} = {of};\n{name}();"));
            }
            // An object whose property is a function, which may capture it.
            10 => {
                let object = Ty::Added(&BOX);
                if program.target(object).is_none() {
                    program.local(object, DEPTH);
                }
                let Some(var) = program.target(object) else {
                    return;
                };
                let hook = program.expr(Ty::Added(&EDIT), DEPTH);
                let value = program.expr(Ty::Str, DEPTH);
                program.line(&format!(
                    "{of}->hook = {hook};\necho ({of}->hook)({value}), \"\\n\";",
                    of = var.name
                ));
                program.cut(&var.name, object);
            }
            _ => {
                let name = program.fresh("$l");
                let one = program.expr(Ty::Str, DEPTH);
                let two = program.expr(Ty::Str, DEPTH);
                program.line(&format!(
                    "Core\\Heap<string> {name} = new Core\\Heap<string>(KFns::compare);\n\
                     {name}->push({one});\n{name}->push({two});\necho {name}->pop(), \"\\n\";"
                ));
            }
        }
    }

    fn expr(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        if let Some(function) = &self.boxed
            && function.returns == ty
            && program.draw.rarely(3)
        {
            let object = boxed(program, depth);
            let args = program.args_of(function, depth)?;
            return Some(format!("{object}->{}({args})", function.name));
        }
        match ty {
            Ty::Int => Some(Self::int(program, depth)),
            Ty::Str => Some(Self::str(program, depth)),
            Ty::Bool => Some(Self::bool(program, depth)),
            Ty::Ints | Ty::Strs => Some(Self::array(program, ty, depth)),
            Ty::Rows | Ty::TextRows => {
                let (of, elem) = if ty == Ty::Rows {
                    (Ty::Ints, Ty::Int)
                } else {
                    (Ty::Strs, Ty::Str)
                };
                let array = program.expr(of, depth);
                let callback = arrow(program, &[elem, Ty::Str], Ty::Str, depth);
                Some(format!("Core\\Arr::groupBy({array}, {callback})"))
            }
            Ty::MaybeInt => {
                let array = program.expr(Ty::Ints, depth);
                let callback = arrow(program, &[Ty::Int], Ty::Bool, depth);
                Some(format!("Core\\Arr::find({array}, {callback})"))
            }
            Ty::MaybeStr => {
                let array = program.expr(Ty::Strs, depth);
                let callback = arrow(program, &[Ty::Str, Ty::Str], Ty::Bool, depth);
                let member = program.draw.one(&["findKey", "find"]);
                Some(format!("Core\\Arr::{member}({array}, {callback})"))
            }
            Ty::Float | Ty::IntOrStr | Ty::Floats | Ty::MaybeStrs => None,
            Ty::Added(_) if ty == Ty::Added(&ANY) => {
                let of = program.expr(Ty::Added(&STEP), depth);
                Some(format!("KFns::any({of})"))
            }
            Ty::Added(_) if ty == Ty::Added(&EDITS) => Some(self.list(program, depth)),
            Ty::Added(_) if ty == Ty::Added(&BOX) => {
                let text = program.expr(Ty::Str, depth);
                Some(format!("(new KBox({text}))"))
            }
            Ty::Added(_) => self.callable(program, ty, depth),
        }
    }
}

/// The members of `KFns` that are the same in every program. `show` calls its
/// argument, and gives the calls back unless another `show` is running.
const FIXED: &str = r#"    public static ?callable(string): string $kept = null;
    private static int $runs = 0;
    private static bool $showing = false;
    public static function twice(string $s): string { return $s . $s; }
    public static function blank(): string { return "bl"; }
    public static function inc(int $n): int { return ($n & 1023) + 1; }
    public static function flip(array<int> $a): array<int> { return Core\Arr::reverse($a); }
    public static function compare(string $a, string $b): int { return Core\Str::compare($b, $a); }
    public static function refuse(string $s): string { throw new LogicError("refused " . $s); }
    public static function any(callable $f): callable { return $f; }
    public static function edits(array<callable(string): string> $f): array<callable(string): string> { return $f; }
    public static function show(callable(): string $f): string {
        bool $outer = KFns::$showing;
        int $runs = KFns::$runs;
        KFns::$showing = true;
        string $out = "";
        try { $out = $f(); } catch (Throwable $e) { $out = "threw"; }
        if (!$outer) { KFns::$showing = false; KFns::$runs = $runs; }
        return $out;
    }
    public static function showStep(callable(int): int $f): string { return KFns::show(fn(): string => $f(3) as string); }
    public static function showEdit(callable(string): string $f): string { return KFns::show(fn(): string => $f("a")); }
    public static function showLists(callable(array<int>): array<int> $f): string { return KFns::show(fn(): string => Core\Json::encode($f([2, 1]))); }
    public static function showAny(callable $f): string { return KFns::show(fn(): string => ($f(3) as int) as string); }
    public static function showEdits(array<callable(string): string> $all): string {
        string $out = "";
        foreach ($all as string $k => callable(string): string $f) { $out .= $k . "=" . KFns::showEdit($f) . ","; }
        return $out;
    }
"#;

/// `KBox` up to its method with a drawn body.
const BOXES: &str = r#"class KBox {
    public string $text;
    public array<int> $list = [1, 2];
    public callable(string): string $hook;
    public function constructor(string $text) { $this->text = $text; $this->hook = KFns::twice; }
    public function reader(): callable(): string { return fn(): string => $this->text; }
    public function sized(): callable(int): int { return fn(int $n): int => $n ^ (Core\Str::length($this->text) as int); }
    public function join(string $s): string { return $this->text . $s; }
    public function with(callable(static): string $f): string { return $f($this); }
    public static function show(KBox $b): string { return $b->text . "|" . KFns::showEdit($b->hook); }
"#;
