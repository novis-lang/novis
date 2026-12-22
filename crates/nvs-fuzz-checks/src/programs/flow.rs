//! The statements of a generated program, its functions and its script.
//!
//! A block's variables leave the scope at its end, so nothing reads one that a
//! path did not assign. Each statement that writes a variable in a loop or in a
//! function is followed by [`Program::cut`], which bounds the value.

use super::{Function, Mode, Param, Program, STATICS, Ty, Var};

/// How deep one expression goes.
const DEPTH: usize = 3;

/// How deep the blocks of one body go.
const NESTED: usize = 3;

impl Program<'_> {
    /// The functions of the program. Each calls the ones before it, and a
    /// recursive one itself.
    pub(super) fn functions(&mut self) -> String {
        let mut all = String::new();
        for _ in 0..=self.draw.pick(4) {
            all.push_str(&self.function());
        }
        all
    }

    /// The scope a body starts with: the static properties.
    fn enter(&mut self, statements: usize) {
        self.vars.clear();
        for (name, ty) in STATICS {
            self.declare(name, ty, true);
        }
        self.statements = statements;
        self.out.clear();
    }

    /// One of the types, those the families added included.
    pub(super) fn ty(&mut self) -> Ty {
        if !self.added.is_empty() && self.draw.rarely(3) {
            return self.added[self.draw.pick(self.added.len())];
        }
        Ty::ALL[self.draw.pick(Ty::ALL.len())]
    }

    fn function(&mut self) -> String {
        let function = self.signature("f");
        if function.recursive {
            self.functions.push(function.clone());
        }
        let text = self.method(&function, "public static", &[]);
        if !function.recursive {
            self.functions.push(function);
        }
        text
    }

    /// The parameters and the result type of a new function, whose name starts
    /// with `prefix`.
    pub(super) fn signature(&mut self, prefix: &str) -> Function {
        let name = self.fresh(prefix);
        let returns = self.ty();
        let recursive = self.draw.rarely(3);
        let mut params = Vec::new();
        for _ in 0..self.draw.pick(4) {
            let mode = if self.draw.rarely(3) {
                Mode::Inout
            } else {
                Mode::Plain
            };
            let ty = self.ty();
            params.push(self.param(ty, mode));
        }
        if self.draw.rarely(3) {
            // A default is a constant, and an array is none.
            let ty = [Ty::Int, Ty::Str, Ty::Bool, Ty::Float][self.draw.pick(4)];
            params.push(self.param(ty, Mode::Default));
        }
        if self.draw.rarely(4) {
            let ty = [Ty::Strs, Ty::Ints, Ty::Rows][self.draw.pick(3)];
            params.push(self.param(ty, Mode::Variadic));
        }
        Function {
            name,
            params,
            returns,
            recursive,
        }
    }

    /// The text of `function` with a drawn body, after `modifiers`. The body has
    /// `own` in scope beside the parameters and the static properties: the
    /// properties of `$this`, for an instance method.
    ///
    /// It replaces the scope and the text being written, so a [`super::Family`]
    /// calls it only while it declares.
    pub(super) fn method(&mut self, function: &Function, modifiers: &str, own: &[Var]) -> String {
        let text = self.write_method(function, modifiers, own);
        self.written.push(function.clone());
        match &self.redrawn {
            Some(redrawn) if redrawn.name == function.name => {
                let data = redrawn.data;
                let edited = self.declared(function);
                self.aside(data, |program| {
                    program.write_method(&edited, modifiers, own)
                })
            }
            _ => text,
        }
    }

    /// [`Program::method`], for a function no edit changes.
    pub(super) fn write_method(
        &mut self,
        function: &Function,
        modifiers: &str,
        own: &[Var],
    ) -> String {
        let returns = function.returns;
        let recursive = function.recursive;
        let count = 1 + self.draw.pick(5);
        self.enter(count);
        self.vars.extend_from_slice(own);
        let mut written = Vec::new();
        if recursive {
            written.push("int $depth".to_owned());
            self.declare("$depth", Ty::Int, false);
        }
        for param in &function.params {
            let ty = param.ty.name();
            let var = format!("${}", param.name);
            written.push(match param.mode {
                Mode::Plain => format!("{ty} {var}"),
                Mode::Inout => format!("inout {ty} {var}"),
                Mode::Default => format!("{ty} {var} = {}", param.ty.constant()),
                Mode::Variadic => {
                    let elem = param.ty.elem().expect("a variadic parameter is an array");
                    format!("{} ...{var}", elem.name())
                }
            });
            self.declare(&var, param.ty, true);
        }
        let early = if recursive {
            "Lib::spent() || $depth <= 0"
        } else {
            "Lib::spent()"
        };
        self.current = Some(function.clone());
        self.line(&format!(
            "if ({early}) {{ return {}; }}",
            returns.constant()
        ));
        // So a run shows which body it has, whatever the drawn statements print.
        if let Some(redrawn) = &self.redrawn
            && redrawn.name == function.name
        {
            let added = if redrawn.longer { "$pAdded, " } else { "" };
            self.line(&format!("echo \"edited \", {added}\"\\n\";"));
        }
        self.body(NESTED - 1);
        if self.draw.pick(2) == 1 {
            self.print_scope();
        }
        let result = self.placed(returns, DEPTH);
        self.line(&format!("return {result};"));
        self.current = None;
        format!(
            "{modifiers} function {}({}): {} {{\n{}}}\n\n",
            function.name,
            written.join(", "),
            returns.name(),
            self.out
        )
    }

    /// The body of an anonymous function with `params` in scope, from its `{` to
    /// its `}`. It returns `returns`, or nothing where that is `None`.
    ///
    /// It reads the variables around it and writes none of them, because a write
    /// would change its own copy. It has the static properties only where
    /// `statics`.
    pub(super) fn closure_body(
        &mut self,
        params: &[Var],
        returns: Option<Ty>,
        statements: usize,
        statics: bool,
    ) -> String {
        let vars = self.vars.clone();
        self.vars.retain(|var| statics || var.name.starts_with('$'));
        for var in &mut self.vars {
            var.writable &= !var.name.starts_with('$');
        }
        self.vars.extend_from_slice(params);
        let out = std::mem::take(&mut self.out);
        // The outer function's name stays, so a recursive call in the body still
        // counts the depth down.
        let outer = self.current.clone();
        self.current = Some(Function {
            name: outer
                .as_ref()
                .map_or_else(String::new, |of| of.name.clone()),
            params: Vec::new(),
            returns: returns.unwrap_or(Ty::Int),
            recursive: outer.as_ref().is_some_and(|of| of.recursive),
        });
        let closures = std::mem::take(&mut self.closures);
        let loops = std::mem::take(&mut self.loops);
        // A body that returns nothing has no `return` with a value.
        let in_finally = std::mem::replace(&mut self.in_finally, returns.is_none());
        let left = std::mem::replace(&mut self.statements, statements);
        if statements > 0 {
            self.body(1);
        }
        if let Some(ty) = returns {
            let result = self.placed(ty, DEPTH - 1);
            self.line(&format!("return {result};"));
        }
        self.statements = left;
        self.in_finally = in_finally;
        self.loops = loops;
        self.closures = closures;
        self.current = outer;
        self.vars = vars;
        let body = std::mem::replace(&mut self.out, out);
        format!("{{\n{body}}}")
    }

    fn param(&mut self, ty: Ty, mode: Mode) -> Param {
        Param {
            name: self.fresh("p"),
            ty,
            mode,
        }
    }

    /// The script: a few variables, groups of statements, and a print of every
    /// variable. Most groups are in a `try`, so a throw in one leaves the rest
    /// to run.
    pub(super) fn script(&mut self) -> String {
        self.enter(0);
        for ty in [Ty::Strs, Ty::TextRows, Ty::Str] {
            self.local(ty, 1);
        }
        for _ in 0..=self.draw.pick(4) {
            self.statements = 2 + self.draw.pick(4);
            if self.draw.rarely(5) {
                self.body(NESTED);
            } else {
                self.line("try {");
                self.block(NESTED - 1);
                self.catch("Throwable");
                self.line("}");
            }
        }
        self.print_scope();
        // Nothing follows it, so it hides no output.
        if self.draw.rarely(4) {
            let when = self.expr(Ty::Bool, 2);
            let text = self.expr(Ty::Str, 2);
            self.line(&format!("if ({when}) {{ exit({text}); }}"));
        }
        std::mem::take(&mut self.out)
    }

    /// Statements until the body's count is used up or the draw ends them.
    fn body(&mut self, nested: usize) {
        loop {
            self.statement(nested);
            if self.statements == 0 || self.draw.rarely(6) {
                return;
            }
        }
    }

    /// The statements of one block, whose variables end with it.
    pub(super) fn block(&mut self, nested: usize) {
        let scope = self.vars.len();
        self.body(nested);
        if self.draw.rarely(3) {
            self.print_scope();
        }
        self.vars.truncate(scope);
    }

    /// `} catch (class $e) {`, a print of the error and of the scope.
    pub(super) fn catch(&mut self, class: &str) {
        let error = self.fresh("$e");
        self.line(&format!(
            "}} catch ({class} {error}) {{\necho {error}->message, \"\\n\";"
        ));
        self.print_scope();
    }

    /// A new variable of `ty`.
    pub(super) fn local(&mut self, ty: Ty, depth: usize) {
        let value = self.placed(ty, depth);
        let name = self.fresh("$l");
        self.line(&format!("{} {name} = {value};", ty.name()));
        self.declare(&name, ty, true);
    }

    /// Bounds the value a statement just wrote to `name`, where the statement
    /// can run again.
    pub(super) fn cut(&mut self, name: &str, ty: Ty) {
        let measured = match ty {
            Ty::Added(_) => ty.shown(name),
            _ => name.to_owned(),
        };
        if ty.grows() && (self.repeated > 0 || self.current.is_some()) {
            self.line(&format!(
                "if (Lib::long({measured})) {{ {name} = {}; }}",
                ty.constant()
            ));
        }
    }

    fn statement(&mut self, nested: usize) {
        self.statements = self.statements.saturating_sub(1);
        let simple = nested == 0;
        match self.draw.pick(if simple { 15 } else { 30 }) {
            0 | 1 => {
                let ty = self.ty();
                self.local(ty, DEPTH);
            }
            2..=4 => self.assign(),
            5..=7 => self.element_write(),
            8 => self.compound(),
            9 => {
                let one = self.expr(Ty::Str, DEPTH);
                let two = self.expr(Ty::Str, DEPTH);
                self.line(&format!("echo {one}, \" \", {two}, \"\\n\";"));
            }
            10 => self.call_statement(),
            11 => self.leave(),
            12..=14 => match self.family() {
                Some(family) => family.statement(self, nested),
                None => self.assign(),
            },
            15..=17 => self.condition(nested),
            18..=20 => self.counted(nested),
            21..=24 => self.foreach(nested),
            25 | 26 => self.guarded(nested),
            27 => self.switch(nested),
            _ => self.converted(),
        }
    }

    fn assign(&mut self) {
        let Some(var) = self.var(|var| var.writable) else {
            return;
        };
        let value = self.placed(var.ty, DEPTH);
        self.line(&format!("{} = {value};", var.name));
        self.cut(&var.name, var.ty);
    }

    /// A write, an append or a removal of one element, at one or two levels.
    fn element_write(&mut self) {
        let Some(var) = self.var(|var| var.writable && var.ty.elem().is_some()) else {
            return;
        };
        let mut place = var.name.clone();
        let mut ty = var.ty;
        while let Some(elem) = ty.elem() {
            if elem.elem().is_none() || self.draw.pick(3) == 0 {
                break;
            }
            let key = self.draw.one(&["\"k\"", "0", "\"m\""]);
            place.push_str(&format!("[{key}]"));
            ty = elem;
        }
        let elem = ty.elem().expect("the walk stops at an array");
        let key = self.draw.one(&["\"k\"", "0", "\"m\"", "5"]);
        match self.draw.pick(6) {
            0 | 1 => {
                let value = self.placed(elem, DEPTH);
                self.line(&format!("{place}[{key}] = {value};"));
            }
            2 | 3 => {
                let value = self.placed(elem, DEPTH);
                self.line(&format!("{place}[] = {value};"));
            }
            4 => self.line(&format!("unset({place}[{key}]);")),
            _ => {
                let value = self.placed(elem, DEPTH);
                let part = format!("{place}[{key}]");
                match elem {
                    Ty::Str => {
                        let value = self.expr(Ty::Str, DEPTH);
                        self.line(&format!("{part} .= {value};"));
                    }
                    Ty::Int => {
                        let value = self.expr(Ty::Int, DEPTH);
                        self.line(&format!("{part} += {value};"));
                    }
                    Ty::Ints | Ty::Strs => {
                        self.line(&format!("{part} = Core\\Arr::reverse({part});"));
                    }
                    _ => self.line(&format!("{part} = {value};")),
                }
            }
        }
        self.cut(&var.name, var.ty);
    }

    /// `.=`, `+=` and `++` on a variable.
    fn compound(&mut self) {
        let Some(var) = self.var(|var| var.writable && matches!(var.ty, Ty::Str | Ty::Int)) else {
            return;
        };
        let value = self.expr(var.ty, DEPTH);
        let line = match (var.ty, self.draw.pick(3)) {
            (Ty::Str, _) => format!("{} .= {value};", var.name),
            (_, 0) => format!("{}++;", var.name),
            (_, 1) => format!("{} -= {value};", var.name),
            _ => format!("{} += {value};", var.name),
        };
        self.line(&line);
        self.cut(&var.name, var.ty);
    }

    /// A call whose result is printed. `inout` arguments are cut after it.
    fn call_statement(&mut self) {
        if self.functions.is_empty() {
            return;
        }
        let at = self.draw.pick(self.functions.len());
        let function = self.functions[at].clone();
        if let Some(call) = self.call_of(&function, DEPTH - 1) {
            let shown = function.returns.shown(&call);
            self.line(&format!("echo {shown}, \"\\n\";"));
        }
    }

    /// A way out under a condition: a throw, a `return`, a `break` or a
    /// `continue`.
    fn leave(&mut self) {
        let when = self.expr(Ty::Bool, DEPTH - 1);
        let returns = self.current.as_ref().map(|function| function.returns);
        let out = match (self.draw.pick(4), returns) {
            (0, Some(ty)) if !self.in_finally => {
                let value = self.placed(ty, DEPTH - 1);
                format!("return {value};")
            }
            (1, _) if self.loops > 0 => "break;".to_owned(),
            (2, _) if self.loops > 0 => "continue;".to_owned(),
            _ => {
                let class = self.draw.one(&["LogicError", "RuntimeError"]);
                let message = self.expr(Ty::Str, 1);
                format!("throw new {class}({message});")
            }
        };
        self.line(&format!("if ({when}) {{ {out} }}"));
    }

    fn condition(&mut self, nested: usize) {
        // A narrowed variable is read once, into one of its narrower type.
        if self.draw.rarely(3)
            && let Some(var) = self.var(|var| matches!(var.ty, Ty::MaybeInt | Ty::MaybeStr))
        {
            let ty = if var.ty == Ty::MaybeInt {
                Ty::Int
            } else {
                Ty::Str
            };
            // The narrowed variable is an `inout` argument of the narrower type.
            if var.writable && var.is_local() && self.draw.pick(2) == 1 {
                let member = if ty == Ty::Int { "bump" } else { "wipeStr" };
                self.line(&format!(
                    "if ({name} != null) {{\necho Lib::{member}(inout {name}), \"\\n\";\n}}",
                    name = var.name
                ));
                return;
            }
            let name = self.fresh("$l");
            self.line(&format!(
                "if ({} != null) {{\n{} {name} = {};",
                var.name,
                ty.name(),
                var.name
            ));
            let scope = self.vars.len();
            // Inside the block the variable has the narrower type.
            let hidden: Vec<_> = self.vars.clone();
            self.vars.retain(|other| other.name != var.name);
            self.declare(&name, ty, true);
            self.block(nested - 1);
            self.vars = hidden;
            debug_assert_eq!(self.vars.len(), scope);
            self.line("}");
            return;
        }
        let when = self.expr(Ty::Bool, DEPTH);
        self.line(&format!("if ({when}) {{"));
        self.block(nested - 1);
        if self.draw.pick(2) == 1 {
            if self.draw.rarely(3) {
                let other = self.expr(Ty::Bool, DEPTH - 1);
                self.line(&format!("}} elseif ({other}) {{"));
                self.block(nested - 1);
            }
            self.line("} else {");
            self.block(nested - 1);
        }
        self.line("}");
    }

    /// The body of a loop.
    pub(super) fn repeat(&mut self, nested: usize) {
        self.loops += 1;
        self.repeated += 1;
        self.block(nested - 1);
        self.repeated -= 1;
        self.loops -= 1;
    }

    /// A `for`, a `while` or a `do` with a constant bound.
    fn counted(&mut self, nested: usize) {
        let bound = self.draw.one(&["3", "2", "4", "1"]);
        let name = self.fresh("$i");
        let scope = self.vars.len();
        match self.draw.pick(3) {
            0 => {
                self.line(&format!(
                    "for (int {name} = 0; {name} < {bound}; {name}++) {{"
                ));
                self.declare(&name, Ty::Int, false);
                self.repeat(nested);
                self.line("}");
            }
            // The count goes first in the body, so a `continue` counts too.
            1 => {
                self.line(&format!(
                    "int {name} = 0;\nwhile ({name} < {bound}) {{\n{name}++;"
                ));
                self.declare(&name, Ty::Int, false);
                self.repeat(nested);
                self.line("}");
            }
            _ => {
                self.line(&format!("int {name} = 0;\ndo {{\n{name}++;"));
                self.declare(&name, Ty::Int, false);
                self.repeat(nested);
                self.line(&format!("}} while ({name} < {bound});"));
            }
        }
        self.vars.truncate(scope);
    }

    fn foreach(&mut self, nested: usize) {
        let scope = self.vars.len();
        let value = self.fresh("$v");
        let key = self.fresh("$k");
        match self.draw.pick(7) {
            // The loop writes each entry back.
            0 | 1 => {
                let Some(var) =
                    self.var(|var| var.writable && var.is_local() && var.ty.elem().is_some())
                else {
                    return;
                };
                let elem = var.ty.elem().expect("an array type");
                self.line(&format!(
                    "foreach ({} as inout {} {value}) {{",
                    var.name,
                    elem.name()
                ));
                self.declare(&value, elem, true);
                self.repeat(nested);
                self.line("}");
                self.vars.truncate(scope);
                self.cut(&var.name, var.ty);
                return;
            }
            // Row `foreach-range`.
            2 => {
                let to = self.draw.one(&["3", "1", "(-1)"]);
                self.line(&format!(
                    "foreach (Core\\Arr::range(1, {to}) as int {value}) {{"
                ));
                self.declare(&value, Ty::Int, false);
            }
            // Row `foreach-keys-or-values`.
            3 => {
                let ty = Ty::ARRAYS[self.draw.pick(Ty::ARRAYS.len())];
                let array = self.expr(ty, DEPTH - 1);
                if self.draw.pick(2) == 0 {
                    self.line(&format!(
                        "foreach (Core\\Arr::keys({array}) as string {value}) {{"
                    ));
                    self.declare(&value, Ty::Str, true);
                } else {
                    let elem = ty.elem().expect("an array type");
                    self.line(&format!(
                        "foreach (Core\\Arr::values({array}) as {} {value}) {{",
                        elem.name()
                    ));
                    self.declare(&value, elem, true);
                }
            }
            choice => {
                let ty = Ty::ARRAYS[self.draw.pick(Ty::ARRAYS.len())];
                let array = self.expr(ty, DEPTH - 1);
                let elem = ty.elem().expect("an array type");
                if choice == 4 {
                    self.line(&format!("foreach ({array} as {} {value}) {{", elem.name()));
                } else {
                    self.line(&format!(
                        "foreach ({array} as string {key} => {} {value}) {{",
                        elem.name()
                    ));
                    self.declare(&key, Ty::Str, true);
                }
                self.declare(&value, elem, true);
            }
        }
        self.repeat(nested);
        self.line("}");
        self.vars.truncate(scope);
    }

    /// A `try` with one or two `catch` clauses, a `finally`, or both.
    fn guarded(&mut self, nested: usize) {
        self.line("try {");
        self.block(nested - 1);
        let shape = self.draw.pick(4);
        if shape != 3 {
            if shape == 1 {
                let class = self.draw.one(&["LogicError", "ArithmeticError"]);
                self.catch(class);
            }
            self.catch("Throwable");
            if self.draw.rarely(3) {
                self.block(nested - 1);
            }
        }
        if shape >= 2 {
            self.line("} finally {");
            let loops = std::mem::take(&mut self.loops);
            let outer = std::mem::replace(&mut self.in_finally, true);
            self.block(nested - 1);
            self.in_finally = outer;
            self.loops = loops;
        }
        self.line("}");
    }

    fn switch(&mut self, nested: usize) {
        let (ty, cases) = match self.draw.pick(2) {
            0 => (Ty::Int, ["0", "2"]),
            _ => (Ty::Str, ["\"a\"", "\"k\""]),
        };
        let subject = self.expr(ty, DEPTH - 1);
        self.line(&format!("switch ({subject}) {{"));
        // `break` leaves the `switch`, so it ends no loop from here.
        for label in cases {
            self.line(&format!("case {label}:"));
            self.block(nested - 1);
            self.line("break;");
        }
        self.line("default:");
        self.block(nested - 1);
        self.line("}");
    }

    /// Row `caught-conversion`: a conversion whose failure is `null`.
    fn converted(&mut self) {
        let Some(var) = self.target(Ty::MaybeInt) else {
            return self.local(Ty::MaybeInt, DEPTH);
        };
        let text = self.expr(Ty::Str, DEPTH - 1);
        let error = self.fresh("$e");
        self.line(&format!(
            "try {{ {name} = {text} as int; }} catch (RuntimeError {error}) {{ {name} = null; }}",
            name = var.name
        ));
    }
}
