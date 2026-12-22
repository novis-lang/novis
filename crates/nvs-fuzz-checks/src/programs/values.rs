//! The expressions of a generated program: one drawn for each wanted type.
//!
//! [`Program::expr`] gives an expression whose own type is exactly the wanted
//! one, so it can stand anywhere. [`Program::placed`] gives one for a position
//! that declares the type, where a bare literal, a `null` or a whole number for
//! a `float` is enough.
//!
//! **One shape is drawn far more often than the rest**, [`Program::borrowed`]:
//! an operand that reads a part of a value, beside a later operand that changes,
//! moves or frees the value (`rule:expressions/an-operand-keeps-its-value-while-later-operands-run`).

use super::{Function, Mode, Program, Ty, Var};

/// An expression that frees the value of `var`: through an `inout` parameter, or,
/// for a property, which no `inout` parameter takes, by writing it.
fn wiped(var: &Var) -> String {
    if var.is_local() {
        format!("Lib::wipe{:?}(inout {})", var.ty, var.name)
    } else if var.name.starts_with('$') {
        let empty = if var.ty == Ty::Str { "\"\"" } else { "[]" };
        format!("Core\\Json::encode({} = {empty})", var.name)
    } else {
        format!("Lib::free{:?}()", var.ty)
    }
}

/// The subscripts a generated program uses. The first two are in every array
/// literal the generator writes.
const KEYS: [&str; 5] = ["\"k\"", "0", "1", "\"m\"", "\"1\""];

impl Program<'_> {
    /// An expression for a position that declares `ty`.
    pub(super) fn placed(&mut self, ty: Ty, depth: usize) -> String {
        match (ty, self.draw.pick(4)) {
            (Ty::MaybeInt | Ty::MaybeStr, 0) => "null".to_owned(),
            (Ty::MaybeInt | Ty::IntOrStr | Ty::Float, 1) => self.expr(Ty::Int, depth),
            (Ty::MaybeStr | Ty::IntOrStr, 2) => self.expr(Ty::Str, depth),
            (_, 0 | 1) if ty.elem().is_some() => self.array_literal(ty, depth),
            _ => self.expr(ty, depth),
        }
    }

    /// An expression whose type is `ty`, with at most `depth` levels below it.
    pub(super) fn expr(&mut self, ty: Ty, depth: usize) -> String {
        if depth == 0 || self.draw.pick(6) == 0 {
            return self.leaf(ty);
        }
        let below = depth - 1;
        // The forms every type has.
        let shared = match self.draw.pick(16) {
            1 | 2 => self.element(ty, below),
            3 | 4 => self.call(ty, below),
            5 => Some(self.ternary(ty, below)),
            6 => Some(self.matched(ty, below)),
            7 => self.assignment(ty, below),
            8..=10 => self
                .family()
                .and_then(|family| family.expr(self, ty, below)),
            _ => None,
        };
        if let Some(text) = shared {
            return text;
        }
        match ty {
            Ty::Int => self.int(below),
            Ty::Float => self.float(below),
            Ty::Bool => self.bool(below),
            Ty::Str => self.str(below),
            Ty::MaybeInt => self.maybe_int(below),
            Ty::MaybeStr => self.maybe_str(below),
            Ty::IntOrStr => {
                let when = self.expr(Ty::Bool, below);
                let int = self.expr(Ty::Int, below);
                let text = self.expr(Ty::Str, below);
                format!("({when} ? {int} : {text})")
            }
            Ty::Ints | Ty::Floats | Ty::Strs | Ty::MaybeStrs | Ty::Rows | Ty::TextRows => {
                self.array(ty, below)
            }
            Ty::Added(_) => {
                let families = self.families.clone();
                families
                    .iter()
                    .find_map(|family| family.expr(self, ty, below))
                    .unwrap_or_else(|| self.leaf(ty))
            }
        }
    }

    /// A variable of `ty`, or a constant when the draw says so or none is in
    /// scope.
    pub(super) fn leaf(&mut self, ty: Ty) -> String {
        if self.draw.pick(4) != 0
            && let Some(var) = self.var(|var| var.ty == ty)
        {
            return var.name;
        }
        match ty {
            Ty::Int => self
                .draw
                .one(&["1", "0", "2", "3", "5", "(-1)", "(-4)", "12", "100"]),
            Ty::Float => self.draw.one(&["0.5", "1.0", "2.25", "(-1.5)"]),
            Ty::Bool => self.draw.one(&["true", "false"]),
            Ty::Str => self.draw.one(&[
                "\"a\"",
                "\"\"",
                "\"B7\"",
                "\"12\"",
                "\"k\"",
                "\"äöü\"",
                "'x,y'",
            ]),
            Ty::MaybeInt => self.draw.one(&["(\"4\" as ?int)", "(\"n\" as ?int)"]),
            Ty::MaybeStr => self.draw.one(&[
                r"Core\Str::before('a=b', '=')",
                r"Core\Str::before('ab', '=')",
            ]),
            Ty::IntOrStr => "(Lib::fill(\"u\") > 5 ? \"u\" : 6)",
            Ty::Ints | Ty::Floats | Ty::Strs | Ty::MaybeStrs | Ty::Rows | Ty::TextRows => {
                return format!("Lib::of{ty:?}({})", ty.constant());
            }
            Ty::Added(added) => added.constant,
        }
        .to_owned()
    }

    fn key(&mut self) -> &'static str {
        self.draw.one(&KEYS)
    }

    /// A read of an element of `ty` out of an array in scope, with a default in
    /// half the cases.
    fn element(&mut self, ty: Ty, depth: usize) -> Option<String> {
        let var = self.var(|var| var.ty.elem() == Some(ty))?;
        let key = self.key();
        if ty == Ty::MaybeStr || self.draw.pick(2) == 1 {
            return Some(format!("{}[{key}]", var.name));
        }
        let default = self.expr(ty, depth);
        Some(format!("({}[{key}] ?? {default})", var.name))
    }

    fn ternary(&mut self, ty: Ty, depth: usize) -> String {
        let when = self.expr(Ty::Bool, depth);
        let yes = self.expr(ty, depth);
        let no = self.expr(ty, depth);
        format!("({when} ? {yes} : {no})")
    }

    fn matched(&mut self, ty: Ty, depth: usize) -> String {
        let one = self.expr(ty, depth);
        let two = self.expr(ty, depth);
        let other = self.expr(ty, depth);
        match self.draw.pick(3) {
            0 => {
                let subject = self.expr(Ty::Int, depth);
                format!("(match ({subject}) {{ 0, 1 => {one}, 2 => {two}, default => {other} }})")
            }
            1 => {
                let subject = self.expr(Ty::Str, depth);
                format!(
                    "(match ({subject}) {{ \"a\" => {one}, \"k\", \"\" => {two}, default => {other} }})"
                )
            }
            _ => {
                let first = self.expr(Ty::Bool, depth);
                let second = self.expr(Ty::Bool, depth);
                format!(
                    "(match (true) {{ {first} => {one}, {second} => {two}, default => {other} }})"
                )
            }
        }
    }

    /// An assignment used as a value.
    fn assignment(&mut self, ty: Ty, depth: usize) -> Option<String> {
        // The value of `$v = 1` has the type of `1`, so only a type whose
        // expressions are exact gives an exact assignment.
        let var = self.target(ty)?;
        let value = self.expr(ty, depth);
        Some(format!("({} = {value})", var.name))
    }

    /// A call of a generated function that returns `ty`.
    fn call(&mut self, ty: Ty, depth: usize) -> Option<String> {
        let fitting: Vec<Function> = self
            .functions
            .iter()
            .filter(|function| function.returns == ty)
            .cloned()
            .collect();
        if fitting.is_empty() {
            return None;
        }
        let function = &fitting[self.draw.pick(fitting.len())];
        self.call_of(function, depth)
    }

    /// A call of `function`, or `None` where an `inout` parameter has no
    /// variable to take.
    pub(super) fn call_of(&mut self, function: &Function, depth: usize) -> Option<String> {
        let args = self.args_of(function, depth)?;
        Some(format!("Fns::{}({args})", function.name))
    }

    /// The arguments of a call of `function`, without the parentheses. `None` as
    /// in [`Self::call_of`].
    pub(super) fn args_of(&mut self, function: &Function, depth: usize) -> Option<String> {
        let named = self.draw.rarely(3);
        let mut args = Vec::new();
        if function.recursive {
            let inside = self
                .current
                .as_ref()
                .is_some_and(|current| current.name == function.name);
            let value = if inside {
                "$depth - 1"
            } else {
                self.draw.one(&["1", "2", "3"])
            };
            args.push(if named {
                format!("depth: {value}")
            } else {
                value.to_owned()
            });
        }
        let mut taken: Vec<String> = Vec::new();
        for param in &function.params {
            let label = if named {
                format!("{}: ", param.name)
            } else {
                String::new()
            };
            match param.mode {
                Mode::Plain => {
                    let value = self.placed(param.ty, depth);
                    args.push(format!("{label}{value}"));
                }
                Mode::Inout => {
                    if self.closures > 0 {
                        return None;
                    }
                    let var = self.var(|var| {
                        var.ty == param.ty
                            && var.writable
                            && var.is_local()
                            && !taken.contains(&var.name)
                    })?;
                    args.push(format!("inout {label}{}", var.name));
                    taken.push(var.name);
                }
                Mode::Default => {
                    if self.draw.pick(2) == 0 {
                        if named {
                            continue;
                        }
                        // Nothing positional may follow an omitted argument.
                        break;
                    }
                    let value = self.placed(param.ty, depth);
                    args.push(format!("{label}{value}"));
                }
                Mode::Variadic => {
                    if named {
                        continue;
                    }
                    let elem = param.ty.elem().expect("a variadic parameter is an array");
                    match self.draw.pick(3) {
                        0 => {}
                        1 => {
                            let spread = self.expr(param.ty, depth);
                            args.push(format!("...{spread}"));
                        }
                        _ => {
                            for _ in 0..2 {
                                let value = self.placed(elem, depth);
                                args.push(value);
                            }
                        }
                    }
                }
            }
        }
        if named && self.draw.pick(2) == 1 {
            args.reverse();
        }
        Some(args.join(", "))
    }

    fn int(&mut self, depth: usize) -> String {
        match self.draw.pick(17) {
            0 | 1 => {
                let op = self.draw.one(&["+", "-", "*", "&", "|", "^"]);
                let left = self.expr(Ty::Int, depth);
                let right = self.expr(Ty::Int, depth);
                format!("({left} {op} {right})")
            }
            2 => {
                let left = self.expr(Ty::Int, depth);
                let by = self.draw.one(&["3", "7", "2"]);
                format!("({left} % {by})")
            }
            3 => {
                let left = self.expr(Ty::Int, depth);
                let right = self.expr(Ty::Int, depth);
                format!("Core\\Math::quotient({left}, {right})")
            }
            4 => {
                let text = self.expr(Ty::Str, depth);
                format!("(Core\\Str::length({text}) as int)")
            }
            5 => {
                let array = self.any_array(depth);
                format!("(Core\\Arr::count({array}) as int)")
            }
            6 => {
                let maybe = self.expr(Ty::MaybeInt, depth);
                let other = self.expr(Ty::Int, depth);
                format!("({maybe} ?? {other})")
            }
            7 => {
                let (value, array) = self.closure(&[("int", Ty::Int)], Ty::Int, Ty::Ints, depth);
                let other = self.leaf(Ty::Int);
                format!("(Core\\Arr::first(Core\\Arr::map({array}, {value})) ?? {other})")
            }
            8 => {
                let left = self.expr(Ty::Int, depth);
                let right = self.expr(Ty::Int, depth);
                format!("({left} <=> {right})")
            }
            9 => {
                let array = self.expr(Ty::Ints, depth);
                format!("(Core\\Arr::sum({array}) as int)")
            }
            10 => {
                let array = self.expr(Ty::Ints, depth);
                let carry = self.fresh("$c");
                let value = self.fresh("$v");
                let start = self.expr(Ty::Int, depth);
                self.closures += 1;
                let scope = self.vars.len();
                self.declare(&carry, Ty::Int, false);
                self.declare(&value, Ty::Int, false);
                let body = self.expr(Ty::Int, depth);
                self.vars.truncate(scope);
                self.closures -= 1;
                format!(
                    "Core\\Arr::reduce({array}, fn(int {carry}, int {value}): int => {body}, {start})"
                )
            }
            11 => {
                // Row `count-of-keys-or-values` of the cheaper forms.
                let array = self.any_array(depth);
                let member = self.draw.one(&["keys", "values"]);
                format!("(Core\\Arr::count(Core\\Arr::{member}({array})) as int)")
            }
            12 => {
                let text = self.expr(Ty::Str, depth);
                let other = self.expr(Ty::Int, depth);
                format!("(({text} as ?int) ?? {other})")
            }
            _ => {
                let text = self.borrowed(depth);
                format!("(Core\\Str::length({text}) as int)")
            }
        }
    }

    fn float(&mut self, depth: usize) -> String {
        let left = self.expr(Ty::Float, depth);
        match self.draw.pick(4) {
            0 => {
                let op = self.draw.one(&["+", "-", "*"]);
                let right = self.expr(Ty::Float, depth);
                format!("({left} {op} {right})")
            }
            1 => {
                let op = self.draw.one(&["*", "+"]);
                let right = self.expr(Ty::Int, depth);
                format!("({left} {op} {right})")
            }
            2 => {
                let right = self.expr(Ty::Int, depth);
                format!("({left} / {right})")
            }
            _ => {
                let array = self.expr(Ty::Floats, depth);
                format!("(Core\\Arr::sum({array}) as float)")
            }
        }
    }

    pub(super) fn bool(&mut self, depth: usize) -> String {
        match self.draw.pick(16) {
            0 | 1 => {
                let op = self.draw.one(&["<", "<=", ">", ">=", "==", "!="]);
                let left = self.expr(Ty::Int, depth);
                let right = self.expr(Ty::Int, depth);
                format!("({left} {op} {right})")
            }
            2 => {
                let op = self.draw.one(&["==", "!="]);
                let left = self.expr(Ty::Str, depth);
                let right = self.expr(Ty::Str, depth);
                format!("({left} {op} {right})")
            }
            3 => {
                let of = self.expr(Ty::Bool, depth);
                format!("(!{of})")
            }
            4 => {
                let op = self.draw.one(&["&&", "||"]);
                let left = self.expr(Ty::Bool, depth);
                let right = self.expr(Ty::Bool, depth);
                format!("({left} {op} {right})")
            }
            5 => {
                let ty = [Ty::MaybeInt, Ty::MaybeStr][self.draw.pick(2)];
                let op = self.draw.one(&["==", "!="]);
                let maybe = self.expr(ty, depth);
                format!("({maybe} {op} null)")
            }
            6 => {
                let of = self.expr(Ty::IntOrStr, depth);
                let ty = self.draw.one(&["int", "string"]);
                format!("({of} is {ty})")
            }
            7 => {
                let array = self.any_array(depth);
                format!("Core\\Arr::isEmpty({array})")
            }
            8 => {
                let array = self.any_array(depth);
                let key = self.expr(Ty::Str, depth);
                match self.draw.pick(2) {
                    0 => format!("Core\\Arr::hasKey({array}, {key})"),
                    // Row `contains-of-keys`.
                    _ => format!("Core\\Arr::contains(Core\\Arr::keys({array}), {key})"),
                }
            }
            9 => {
                let array = self.expr(Ty::Strs, depth);
                let value = self.expr(Ty::Str, depth);
                match self.draw.pick(2) {
                    0 => format!("Core\\Arr::contains({array}, {value})"),
                    _ => format!("Core\\Arr::contains(Core\\Arr::values({array}), {value})"),
                }
            }
            10 => {
                // The rows that compare two texts by one mapping.
                let member = self.draw.one(&["lower", "fold"]);
                let op = self.draw.one(&["==", "!="]);
                let left = self.expr(Ty::Str, depth);
                if self.draw.pick(2) == 0 {
                    return format!("(Core\\Str::{member}({left}) {op} \"b7\")");
                }
                let right = self.expr(Ty::Str, depth);
                format!("(Core\\Str::{member}({left}) {op} Core\\Str::{member}({right}))")
            }
            11 => {
                let text = self.expr(Ty::Str, depth);
                let op = self.draw.one(&["==", "!="]);
                format!("(Core\\Regex::match({text}, \"[a-c]\") {op} null)")
            }
            12 | 13 => {
                // The rows that stop a `filter` at its first match.
                let ty = [Ty::Ints, Ty::Strs][self.draw.pick(2)];
                let array = self.filtered(ty, depth);
                match self.draw.pick(3) {
                    0 => format!("Core\\Arr::isEmpty({array})"),
                    1 => format!("(Core\\Arr::count({array}) == 0)"),
                    _ => format!("(Core\\Arr::count({array}) > 0)"),
                }
            }
            _ => {
                let left = self.borrowed(depth);
                let right = self.expr(Ty::Str, depth);
                format!("({left} == {right})")
            }
        }
    }

    fn str(&mut self, depth: usize) -> String {
        match self.draw.pick(24) {
            0 | 1 => {
                // A string of its own on the heap: a literal is never freed.
                let of = self.draw.one(&["\"x\"", "\"yz\"", "\"q,\""]);
                let times = self.draw.one(&["9", "2", "17"]);
                format!("Core\\Str::repeat({of}, {times})")
            }
            2 | 3 => {
                let left = self.expr(Ty::Str, depth);
                let right = self.expr(Ty::Str, depth);
                format!("({left} . {right})")
            }
            4 => {
                let left = self.expr(Ty::Str, depth);
                let middle = self.expr(Ty::Int, depth);
                let right = self.expr(Ty::Str, depth);
                format!("({left} . ({middle} as string) . {right})")
            }
            5 | 6 => self.interpolated(),
            7 | 8 => {
                let member = self
                    .draw
                    .one(&["upper", "lower", "trim", "reverse", "upperFirst"]);
                let of = self.expr(Ty::Str, depth);
                format!("Core\\Str::{member}({of})")
            }
            9 => {
                let of = self.expr(Ty::Str, depth);
                let from = self.draw.one(&["0", "1", "-2"]);
                let length = self.draw.one(&["3", "1", "null"]);
                format!("Core\\Str::slice({of}, {from}, {length})")
            }
            10 => {
                let of = self.expr(Ty::Str, depth);
                let from = self.draw.one(&["\"a\"", "\"x\"", "\"1\""]);
                let to = self.draw.one(&["\"\"", "\"bb\"", "\"x\""]);
                format!("Core\\Str::replace({of}, {from}, {to})")
            }
            11 => {
                let of = self.expr(Ty::Str, depth);
                format!("Core\\Str::padEnd({of}, 12, \"*\")")
            }
            12 => {
                let ty = [Ty::Int, Ty::Float, Ty::Bool, Ty::IntOrStr][self.draw.pick(4)];
                let of = self.expr(ty, depth);
                format!("({of} as string)")
            }
            13 => {
                let array = self.expr(Ty::Strs, depth);
                format!("Core\\Str::join({array}, \"-\")")
            }
            14 => {
                let maybe = self.expr(Ty::MaybeStr, depth);
                let other = self.expr(Ty::Str, depth);
                format!("({maybe} ?? {other})")
            }
            15 => {
                let array = self.any_array(depth);
                format!("Core\\Json::encode({array})")
            }
            _ => self.borrowed(depth),
        }
    }

    /// A double-quoted string over one or two variables or elements.
    fn interpolated(&mut self) -> String {
        let mut text = String::from("\"i");
        for _ in 0..=self.draw.pick(2) {
            // A static property cannot open an interpolation.
            let Some(var) = self.var(|var| {
                var.name.starts_with('$')
                    && matches!(var.ty, Ty::Int | Ty::Str | Ty::Ints | Ty::Strs)
            }) else {
                break;
            };
            text.push('{');
            text.push_str(&var.name);
            if var.ty.elem().is_some() {
                let key = self.key();
                text.push_str(&format!("[{key}]"));
            }
            text.push_str("}.");
        }
        text.push('"');
        text
    }

    fn maybe_int(&mut self, depth: usize) -> String {
        match self.draw.pick(4) {
            0 => {
                let text = self.expr(Ty::Str, depth);
                format!("({text} as ?int)")
            }
            1 => {
                let array = self.expr(Ty::Ints, depth);
                let member = self.draw.one(&["first", "last"]);
                format!("Core\\Arr::{member}({array})")
            }
            2 => {
                // Row `first-of-filter`.
                let array = self.filtered(Ty::Ints, depth);
                format!("Core\\Arr::first({array})")
            }
            _ => {
                let array = self.expr(Ty::Ints, depth);
                format!("Core\\Arr::first(Core\\Arr::values({array}))")
            }
        }
    }

    fn maybe_str(&mut self, depth: usize) -> String {
        match self.draw.pick(5) {
            0 => {
                let array = self.expr(Ty::Strs, depth);
                let member = self.draw.one(&["first", "last"]);
                format!("Core\\Arr::{member}({array})")
            }
            1 => {
                let array = self.any_array(depth);
                match self.draw.pick(2) {
                    0 => format!("Core\\Arr::firstKey({array})"),
                    _ => format!("Core\\Arr::first(Core\\Arr::keys({array}))"),
                }
            }
            2 => {
                let array = self.filtered(Ty::Strs, depth);
                format!("Core\\Arr::first({array})")
            }
            3 => {
                let array = self.filtered(Ty::Ints, depth);
                format!("Core\\Arr::firstKey({array})")
            }
            _ => {
                let of = self.expr(Ty::Str, depth);
                format!("Core\\Str::before({of}, \"x\")")
            }
        }
    }

    pub(super) fn any_array(&mut self, depth: usize) -> String {
        let ty = Ty::ARRAYS[self.draw.pick(Ty::ARRAYS.len())];
        self.expr(ty, depth)
    }

    /// An array literal that holds `"k"` and `0`, for a position that declares
    /// `ty`.
    fn array_literal(&mut self, ty: Ty, depth: usize) -> String {
        let elem = ty.elem().expect("an array type");
        let below = depth.saturating_sub(1);
        match self.draw.pick(6) {
            4 => "[]".to_owned(),
            // Keys the program computes, which may be equal.
            5 => {
                let key = self.expr(Ty::Str, below);
                let one = self.placed(elem, below);
                let two = self.placed(elem, below);
                format!("[{key} => {one}, \"k\" => {two}, 0 => {two}]")
            }
            _ => {
                let one = self.placed(elem, below);
                let two = self.placed(elem, below);
                if self.draw.pick(2) == 0 {
                    return format!("[\"k\" => {one}, {two}]");
                }
                let three = self.placed(elem, below);
                format!("[{one}, \"k\" => {two}, {three}]")
            }
        }
    }

    /// `(callback, array)`: an anonymous function over the entries of an array
    /// of type `of`, whose parameters are `params` and whose result is `returns`.
    pub(super) fn closure(
        &mut self,
        params: &[(&str, Ty)],
        returns: Ty,
        of: Ty,
        depth: usize,
    ) -> (String, String) {
        let array = self.expr(of, depth);
        self.closures += 1;
        let scope = self.vars.len();
        let mut list = Vec::new();
        for (name, ty) in params {
            let var = self.fresh("$v");
            list.push(format!("{name} {var}"));
            self.declare(&var, *ty, false);
        }
        let body = self.expr(returns, depth);
        self.vars.truncate(scope);
        self.closures -= 1;
        (
            format!("fn({}): {} => {body}", list.join(", "), returns.name()),
            array,
        )
    }

    /// `Core\Arr::filter` over an array of `ty`, with a callback that tests the
    /// value, the key too, or another array.
    fn filtered(&mut self, ty: Ty, depth: usize) -> String {
        let elem = ty.elem().expect("an array type");
        let value = (elem.name(), elem);
        if matches!(ty, Ty::Ints | Ty::Strs) && self.draw.rarely(4) {
            // Row `filter-contains`.
            let array = self.expr(ty, depth);
            let other = self.leaf(ty);
            let var = self.fresh("$v");
            let not = self.draw.one(&["!", ""]);
            return format!(
                "Core\\Arr::filter({array}, fn({} {var}): bool => {not}Core\\Arr::contains({other}, {var}))",
                elem.name()
            );
        }
        let (callback, array) = if self.draw.rarely(3) {
            self.closure(&[value, ("string", Ty::Str)], Ty::Bool, ty, depth)
        } else {
            self.closure(&[value], Ty::Bool, ty, depth)
        };
        format!("Core\\Arr::filter({array}, {callback})")
    }

    fn array(&mut self, ty: Ty, depth: usize) -> String {
        let elem = ty.elem().expect("an array type");
        let own = match (ty, self.draw.pick(5)) {
            (Ty::Strs, 1) => {
                let array = self.any_array(depth);
                Some(format!("Core\\Arr::keys({array})"))
            }
            (Ty::Strs, 2) => {
                let text = self.expr(Ty::Str, depth);
                Some(format!("Core\\Str::split({text}, \",\")"))
            }
            (Ty::Strs, 3) => {
                let (callback, array) = self.closure(&[("int", Ty::Int)], Ty::Str, Ty::Ints, depth);
                Some(format!("Core\\Arr::map({array}, {callback})"))
            }
            (Ty::Ints, 1) => {
                let (callback, array) =
                    self.closure(&[("string", Ty::Str)], Ty::Int, Ty::Strs, depth);
                Some(format!("Core\\Arr::map({array}, {callback})"))
            }
            (Ty::Ints | Ty::Floats, 2) | (Ty::Strs, 4) => {
                let array = self.expr(ty, depth);
                Some(self.sorted(ty, &array))
            }
            (Ty::Rows, 1) => {
                let (callback, array) =
                    self.closure(&[("int", Ty::Int)], Ty::Ints, Ty::Ints, depth);
                Some(format!("Core\\Arr::map({array}, {callback})"))
            }
            _ => None,
        };
        if let Some(own) = own {
            return own;
        }
        match self.draw.pick(15) {
            0 | 1 => {
                let literal = self.array_literal(ty, depth);
                format!("Lib::of{ty:?}({literal})")
            }
            2 => {
                let array = self.expr(ty, depth);
                let member = self
                    .draw
                    .one(&["reverse", "values", "withoutFirst", "withoutLast"]);
                format!("Core\\Arr::{member}({array})")
            }
            3 => {
                let array = self.expr(ty, depth);
                let from = self.draw.one(&["1", "0", "-2"]);
                let length = self.draw.one(&["2", "null", "1"]);
                format!("Core\\Arr::slice({array}, {from}, {length})")
            }
            4 => self.filtered(ty, depth),
            5 => {
                let (callback, array) = self.closure(&[(elem.name(), elem)], elem, ty, depth);
                format!("Core\\Arr::map({array}, {callback})")
            }
            6 | 7 => {
                let array = self.expr(ty, depth);
                let member = self.draw.one(&["append", "prepend"]);
                let value = self.expr(elem, depth);
                format!("Core\\Arr::{member}({array}, {value})")
            }
            8 | 9 => {
                let array = self.expr(ty, depth);
                let value = self.placed(elem, depth);
                let list = match self.draw.pick(4) {
                    0 => format!("[...{array}, {value}]"),
                    1 => format!("[{value}, ...{array}]"),
                    2 => format!("[...{array}, \"k\" => {value}]"),
                    _ => {
                        let other = self.expr(ty, depth);
                        format!("[...{array}, ...{other}]")
                    }
                };
                format!("Lib::of{ty:?}({list})")
            }
            10 | 11 => {
                let member = self.draw.one(&["overlay", "underlay", "appendAll"]);
                let one = self.expr(ty, depth);
                let two = self.expr(ty, depth);
                format!("Core\\Arr::{member}({one}, {two})")
            }
            12 => {
                let array = self.expr(ty, depth);
                let from = self.draw.one(&["0", "1", "-1"]);
                let count = self.draw.one(&["1", "0", "2"]);
                let other = self.expr(ty, depth);
                format!("Core\\Arr::replaceRange({array}, {from}, {count}, {other})")
            }
            13 => {
                let array = self.expr(ty, depth);
                let value = self.expr(elem, depth);
                format!("Core\\Arr::padEnd({array}, 4, {value})")
            }
            _ => {
                let array = self.expr(ty, depth);
                format!("Lib::of{ty:?}({array})")
            }
        }
    }

    /// `Core\Arr::sort`, with a comparator of a cheaper form's shape for the
    /// numbers.
    fn sorted(&mut self, ty: Ty, array: &str) -> String {
        if ty == Ty::Strs || self.draw.pick(3) == 0 {
            return format!("Core\\Arr::sort({array})");
        }
        let elem = ty.elem().expect("an array type").name();
        let one = self.fresh("$v");
        let two = self.fresh("$v");
        let (left, right) = if self.draw.pick(2) == 0 {
            (&one, &two)
        } else {
            (&two, &one)
        };
        format!(
            "Core\\Arr::sort({array}, {{comparator: fn({elem} {one}, {elem} {two}): int => {left} * 2 <=> {right} * 2}})"
        )
    }

    /// A string made of a part of a value and of a later operand that changes,
    /// moves or frees the value.
    fn borrowed(&mut self, depth: usize) -> String {
        if self.closures > 0 {
            return self.leaf(Ty::Str);
        }
        let Some(var) =
            self.var(|var| var.writable && (Ty::ARRAYS.contains(&var.ty) || var.ty == Ty::Str))
        else {
            return self.leaf(Ty::Str);
        };
        // The part, and its type.
        let mut part = var.name.clone();
        let mut ty = var.ty;
        let mut path = String::new();
        while let Some(elem) = ty.elem() {
            if !path.is_empty() && self.draw.pick(3) == 0 {
                break;
            }
            let key = self.draw.one(&KEYS[..2]);
            path.push_str(&format!("[{key}]"));
            part = format!("{}{path}", var.name);
            ty = elem;
        }
        let later = self.disturbed(&var, &path, ty, depth);
        if ty.elem().is_some() {
            return match self.draw.pick(3) {
                0 => format!("Lib::pair{ty:?}({part}, {later})"),
                1 => format!("(Core\\Json::encode({part}) . {later})"),
                _ => {
                    let rows = if ty == Ty::Ints {
                        Ty::Rows
                    } else {
                        Ty::TextRows
                    };
                    format!("(Core\\Json::encode(Lib::of{rows:?}([{part}])) . {later})")
                }
            };
        }
        if ty != Ty::Str {
            // A number, or a value that may be `null`, as text.
            return format!("(Core\\Json::encode({part}) . {later})");
        }
        match self.draw.pick(8) {
            0 | 1 => format!("({part} . {later})"),
            2 => format!("Lib::pairStr({part}, {later})"),
            3 => format!("Core\\Str::join([{part}, {later}], \"+\")"),
            4 if part.starts_with('$') => format!("(\"<{{{part}}}\" . {later})"),
            4 | 5 => format!("({part} . \"-\" . {later} . \"-\")"),
            6 => {
                let when = self.expr(Ty::Bool, depth);
                format!("(({when} ? {part} : \"z\") . {later})")
            }
            _ if path.is_empty() => format!("({part} . {later} . {part})"),
            _ => format!("(({part} ?? \"n\") . {later})"),
        }
    }

    /// A string whose making changes, moves or frees the value of `var`. The
    /// part `path` of it, of type `ty`, is what an earlier operand reads.
    fn disturbed(&mut self, var: &Var, path: &str, ty: Ty, depth: usize) -> String {
        let name = &var.name;
        if !path.is_empty() && self.draw.pick(4) == 0 {
            // The part alone is replaced.
            let value = self.expr(ty, depth);
            return format!("Core\\Json::encode({name}{path} = {value})");
        }
        if var.ty == Ty::Str {
            return match self.draw.pick(3) {
                0 => wiped(var),
                1 => {
                    let value = self.expr(Ty::Str, depth);
                    format!("({name} = {value})")
                }
                _ => format!("({name} .= Core\\Str::repeat(\"g\", 9))"),
            };
        }
        let of = var.ty;
        match self.draw.pick(6) {
            0 => format!("Lib::drain{of:?}({name})"),
            1 => wiped(var),
            2 => {
                let member = self
                    .draw
                    .one(&["withoutFirst", "reverse", "values", "withoutLast"]);
                format!("Core\\Json::encode(Core\\Arr::{member}({name}))")
            }
            3 => {
                let value = self.expr(of, depth);
                format!("Core\\Json::encode({name} = {value})")
            }
            4 => {
                let member = self.draw.one(&["withoutFirst", "reverse", "withoutLast"]);
                format!("Core\\Json::encode({name} = Core\\Arr::{member}({name}))")
            }
            _ => format!("Lib::pair{of:?}({name}, {})", wiped(var)),
        }
    }
}
