//! The generators of a generated program, and the loops that read them.
//!
//! `GMake` has the drawn generators, with drawn code between their `yield`s.
//! `GLib` has fixed ones, and the functions that read an iterator it is given:
//! `peek…` (one step), `first…`, `late…` (steps made after a later argument) and
//! `pair…` (two iterators in turn). `GBag` is a class that is `Iterable`, and in
//! half the programs `KeyedIterable` too.
//!
//! **Every generator ends.** An array gives each entry once, and a loop over
//! another iterator inside a generator stops after [`DRAINED`] values. So a
//! generator wrapped around itself many times still gives a bounded number.
//!
//! **A loud generator is never in the scope of a program.** A generator is loud
//! when it has a `finally`, which prints at the moment the last reference to a
//! suspended generator ends. For a variable, the language promises that moment
//! only between its last use and the end of its function
//! (`rule:iteration/generators`). So the iterator types have quiet ones alone,
//! and a loud one is written where its loop, its call or an assignment to its
//! variable ends it.
//!
//! No program has `yield from` or a `yield` with a key, because neither
//! compiles (`rule:iteration/one-way-only`). A loop that yields each value of
//! another generator, and the keyed loop over a `GBag`, are written instead.

use std::fmt::Write as _;

use super::{Added, Family, Function, Mode, Param, Program, STATICS, Ty, Var};

/// How deep an expression of a declared body or of a statement goes.
const DEPTH: usize = 2;

/// How many values a generator reads of another iterator before it stops.
const DRAINED: usize = 9;

static INTS: Added = Added {
    name: "Iterator<int>",
    constant: "GLib::ofInt()",
    elem: None,
    shown: "GLib::peekInt(@)",
    grows: false,
};

static STRS: Added = Added {
    name: "Iterator<string>",
    constant: "GLib::ofStr()",
    elem: None,
    shown: "GLib::peekStr(@)",
    grows: false,
};

static LISTS: Added = Added {
    name: "Iterator<array<string>>",
    constant: "GLib::ofStrs()",
    elem: None,
    shown: "GLib::peekStrs(@)",
    grows: false,
};

static BAG: Added = Added {
    name: "GBag",
    constant: "(new GBag([\"g\", \"k\" => \"h\"]))",
    elem: None,
    shown: "GBag::show(@)",
    grows: true,
};

/// A type of iterator a variable of the program can have.
#[derive(Clone, Copy)]
struct Held {
    ty: Ty,
    elem: Ty,
    /// The array type with the same elements.
    array: Ty,
}

const HELD: [Held; 3] = [
    Held {
        ty: Ty::Added(&INTS),
        elem: Ty::Int,
        array: Ty::Ints,
    },
    Held {
        ty: Ty::Added(&STRS),
        elem: Ty::Str,
        array: Ty::Strs,
    },
    Held {
        ty: Ty::Added(&LISTS),
        elem: Ty::Strs,
        array: Ty::TextRows,
    },
];

/// A generator of `GMake`.
struct Made {
    /// `returns` is the type of one value it yields.
    function: Function,
    loud: bool,
}

/// The generators of one program.
#[derive(Default)]
pub(super) struct Generators {
    held: Vec<Held>,
    made: Vec<Made>,
    /// Whether `GBag` is `KeyedIterable` too.
    keyed: bool,
}

impl Family for Generators {
    fn declare(&mut self, program: &mut Program<'_>) -> String {
        self.keyed = program.draw.pick(2) == 1;
        let mut text = bag(program, self.keyed);
        program.add_type(&BAG);

        let count = 2 + program.draw.pick(2);
        self.held.extend_from_slice(&HELD[..count]);
        text.push_str(&library(&self.held));
        for added in [&INTS, &STRS, &LISTS].into_iter().take(count) {
            program.add_type(added);
        }

        text.push_str("\nfinal class GMake {\n");
        for _ in 0..=program.draw.pick(3) {
            let loud = program.draw.pick(2) == 1;
            text.push_str(&self.generator(program, loud));
        }
        text.push_str("}\n");
        text
    }

    fn statement(&self, program: &mut Program<'_>, nested: usize) {
        let simple = nested == 0;
        match program.draw.pick(if simple { 6 } else { 15 }) {
            0 => {
                let text = self.peeked(program, DEPTH);
                program.line(&format!("echo {text}, \"\\n\";"));
            }
            1 => {
                let ty = self.held(program).ty;
                program.local(ty, DEPTH);
            }
            2 => self.last_reference(program),
            3 => self.replaced(program),
            4 => self.side_by_side(program),
            5 => self.moved(program),
            6 | 7 => self.walked(program, nested),
            8 | 9 => self.driven(program, nested),
            10 | 11 => self.over_bag(program, nested),
            _ => self.abandoned(program, nested),
        }
    }

    fn expr(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        if ty == Ty::Added(&BAG) {
            let items = program.placed(Ty::Strs, depth);
            return Some(format!("(new GBag({items}))"));
        }
        if let Some(held) = self.held.iter().find(|held| held.ty == ty) {
            return Some(self.iterator(program, *held, depth));
        }
        match ty {
            Ty::Int => Some(match program.draw.pick(3) {
                0 => self.first(program, HELD[0], depth),
                1 => {
                    let held = self.held(program);
                    let of = self.iterator(program, held, depth);
                    format!("(Core\\Arr::count(Core\\Arr::from({of})) as int)")
                }
                _ => {
                    let of = self.iterator(program, HELD[0], depth);
                    format!("(Core\\Arr::sum(Core\\Arr::from({of})) as int)")
                }
            }),
            Ty::Str => Some(self.text(program, depth)),
            Ty::Bool => {
                let held = self.held(program);
                let of = self.iterator(program, held, depth);
                Some(format!("{of}->advance()"))
            }
            _ => self.collected(program, ty, depth),
        }
    }
}

/// The class `GBag`, whose `iterate` is a generator over its own property with
/// drawn code between the values.
fn bag(program: &mut Program<'_>, keyed: bool) -> String {
    let mut text = String::new();
    if keyed {
        text.push_str(
            r"
final class GCursor implements KeyedIterator<string, string> {
    private array<string> $items;
    private array<string> $keys;
    private int $at = -1;
    public function constructor(array<string> $items) { $this->items = $items; $this->keys = Core\Arr::keys($items); }
    public function advance(): bool { $this->at = $this->at + 1; return $this->at < (Core\Arr::count($this->keys) as int); }
    public function key(): string { return $this->keys[$this->at]; }
    public function current(): string { return $this->items[$this->key()]; }
}
",
        );
    }
    let more = if keyed {
        ", KeyedIterable<string, string>"
    } else {
        ""
    };
    let _ = write!(
        text,
        r"
final class GBag implements Iterable<string>{more} {{
    public array<string> $items;
    public function constructor(array<string> $items) {{ $this->items = $items; }}
    public static function show(GBag $bag): string {{ return Core\Json::encode($bag->items); }}
"
    );
    if keyed {
        text.push_str(
            "    public function iterateKeyed(): KeyedIterator<string, string> { return new GCursor($this->items); }\n",
        );
    }
    enter(program);
    program.declare("$this->items", Ty::Strs, true);
    let value = program.fresh("$v");
    program.line(&format!("foreach ($this->items as string {value}) {{"));
    program.declare(&value, Ty::Str, true);
    if program.draw.pick(2) == 1 {
        between(program);
    }
    program.line(&format!("yield {value};"));
    between(program);
    program.line("}");
    let body = leave(program);
    let _ = write!(
        text,
        "    public function iterate(): Iterator<string> {{\n{body}}}\n}}\n"
    );
    text
}

/// The class `GLib`, with one set of functions for each type of `held`.
fn library(held: &[Held]) -> String {
    let mut text = String::from(
        r"
final class GStep implements Iterator<int> {
    private int $at = 0;
    private int $last;
    public function constructor(int $last) { $this->last = $last; }
    public function advance(): bool { $this->at = $this->at + 1; return $this->at <= $this->last; }
    public function current(): int { return $this->at * 3; }
}

final class GLib {
    public static function steps(int $last): Iterator<int> { return new GStep($last & 3); }
",
    );
    for Held { elem, array, .. } in held {
        let name = elem.name();
        let constant = elem.constant();
        let _ = write!(
            text,
            r#"
    public static function of{elem:?}(): Iterator<{name}> {{ yield {constant}; yield {constant}; }}
    public static function over{elem:?}({list} $a): Iterator<{name}> {{
        foreach ($a as {name} $v) {{ $a = []; Lib::fill("o"); yield $v; $a[] = $v; }}
        foreach ($a as {name} $w) {{ yield $w; }}
    }}
    public static function peek{elem:?}(Iterator<{name}> $it): string {{
        try {{ return $it->advance() ? Core\Json::encode($it->current()) : "end"; }}
        catch (Throwable $e) {{ return "threw"; }}
    }}
    public static function first{elem:?}(Iterator<{name}> $it, {name} $or): {name} {{ return $it->advance() ? $it->current() : $or; }}
    public static function late{elem:?}(Iterator<{name}> $it, string $b): string {{
        return $b . GLib::peek{elem:?}($it) . GLib::peek{elem:?}($it);
    }}
    public static function pair{elem:?}(Iterator<{name}> $a, Iterator<{name}> $b): string {{
        string $s = "";
        while ($a->advance()) {{ $s .= Core\Json::encode($a->current()) . GLib::peek{elem:?}($b); }}
        return $s;
    }}
"#,
            list = array.name(),
        );
    }
    text.push_str("}\n");
    text
}

/// Starts the body of a generator, with the static properties in scope. The body
/// is no function the program knows, so no drawn statement writes a `return`
/// with a value, and it counts as repeated, so each value written is cut back.
fn enter(program: &mut Program<'_>) {
    program.vars.clear();
    for (name, ty) in STATICS {
        program.declare(name, ty, true);
    }
    program.out.clear();
    program.current = None;
    program.repeated += 1;
    program.line("if (Lib::spent()) { return; }");
}

/// Ends a body [`enter`] started, and gives its text.
fn leave(program: &mut Program<'_>) -> String {
    program.repeated -= 1;
    std::mem::take(&mut program.out)
}

/// Drawn statements between two `yield`s of a loop.
fn between(program: &mut Program<'_>) {
    program.statements = 1 + program.draw.pick(2);
    program.repeat(2);
}

/// `yield` of a drawn value, or of the variable `own`.
fn yielded(program: &mut Program<'_>, elem: Ty, own: &str) {
    if program.draw.pick(2) == 0 {
        program.line(&format!("yield {own};"));
    } else {
        let value = program.placed(elem, DEPTH);
        program.line(&format!("yield {value};"));
    }
}

/// A new value in `own` between two `yield`s of it. The reader still has the
/// first value while the body changes its own.
fn changed(program: &mut Program<'_>, elem: Ty, own: &str) {
    program.line(&format!("yield {own};"));
    let value = program.placed(elem, DEPTH);
    program.line(&format!("{own} = {value};"));
    program.cut(own, elem);
    program.line(&format!("yield {own};"));
}

/// A loop over an array that yields each entry. The `inout` form writes each
/// entry after its `yield`, and the generator yields a part of the array then.
fn entries(program: &mut Program<'_>, elem: Ty, own: &str) {
    let fitting: Vec<Ty> = Ty::ARRAYS
        .into_iter()
        .filter(|array| array.elem() == Some(elem))
        .collect();
    let Some(&array) = fitting.first() else {
        return changed(program, elem, own);
    };
    let scope = program.vars.len();
    let value = program.fresh("$v");
    let name = elem.name();
    let written = program.var(|var| var.ty == array && var.writable && var.is_local());
    if program.draw.pick(2) == 1
        && let Some(var) = written
    {
        program.line(&format!(
            "foreach ({} as inout {name} {value}) {{\nyield {value};",
            var.name
        ));
        program.declare(&value, elem, true);
        let next = program.placed(elem, DEPTH);
        program.line(&format!("{value} = {next};"));
        program.cut(&value, elem);
        between(program);
        program.line("}");
        program.vars.truncate(scope);
        program.cut(&var.name, array);
        return;
    }
    let of = program.expr(array, DEPTH);
    program.line(&format!("foreach ({of} as {name} {value}) {{"));
    program.declare(&value, elem, true);
    program.line(&format!("yield {value};"));
    between(program);
    program.line("}");
    program.vars.truncate(scope);
}

/// `yield` in each part of a `try` with a `catch`.
fn caught(program: &mut Program<'_>, elem: Ty, own: &str) {
    program.line("try {");
    yielded(program, elem, own);
    let when = program.expr(Ty::Bool, DEPTH);
    let message = program.expr(Ty::Str, 1);
    program.line(&format!(
        "if ({when}) {{ throw new RuntimeError({message}); }}"
    ));
    yielded(program, elem, own);
    program.catch("Throwable");
    yielded(program, elem, own);
    program.line("}");
}

/// `yield` in the cases of a `switch` over a number or a text.
fn switched(program: &mut Program<'_>, elem: Ty, own: &str) {
    let (ty, label) = match program.draw.pick(2) {
        0 => (Ty::Int, "0"),
        _ => (Ty::Str, "\"a\""),
    };
    let subject = program.expr(ty, DEPTH);
    program.line(&format!("switch ({subject}) {{\ncase {label}:"));
    yielded(program, elem, own);
    program.line("break;\ndefault:");
    yielded(program, elem, own);
    program.line("}");
}

impl Generators {
    /// One of the iterator types of the program.
    fn held(&self, program: &mut Program<'_>) -> Held {
        self.held[program.draw.pick(self.held.len())]
    }

    /// A generator that `wanted` takes.
    fn made(&self, program: &mut Program<'_>, wanted: impl Fn(&Made) -> bool) -> Option<&Made> {
        let fitting: Vec<&Made> = self.made.iter().filter(|made| wanted(made)).collect();
        if fitting.is_empty() {
            return None;
        }
        Some(fitting[program.draw.pick(fitting.len())])
    }

    /// Adds one generator, and gives its text. It reads the generators before it
    /// alone, and a quiet one reads quiet ones alone.
    fn generator(&mut self, program: &mut Program<'_>, loud: bool) -> String {
        let elem = if program.draw.rarely(4) {
            program.ty()
        } else {
            self.held(program).elem
        };
        let mut params = Vec::new();
        for _ in 0..program.draw.pick(3) {
            params.push(Param {
                name: program.fresh("p"),
                ty: program.ty(),
                mode: Mode::Plain,
            });
        }
        if program.draw.rarely(3) {
            params.push(Param {
                name: program.fresh("p"),
                ty: Ty::Int,
                mode: Mode::Default,
            });
        }
        let function = Function {
            name: program.fresh("g"),
            params,
            returns: elem,
            recursive: false,
        };

        enter(program);
        let mut written = Vec::new();
        for param in &function.params {
            let default = if param.mode == Mode::Default {
                format!(" = {}", param.ty.constant())
            } else {
                String::new()
            };
            written.push(format!("{} ${}{default}", param.ty.name(), param.name));
            program.declare(&format!("${}", param.name), param.ty, true);
        }
        let own = program.fresh("$l");
        let value = program.placed(elem, DEPTH);
        program.line(&format!("{} {own} = {value};", elem.name()));
        program.declare(&own, elem, true);
        if loud {
            program.line("try {");
        }
        for _ in 0..=program.draw.pick(3) {
            self.part(program, elem, &own, loud);
        }
        if loud {
            program.line(&format!("}} finally {{\necho \"[{}]\";", function.name));
            if program.draw.pick(2) == 1 {
                let outer = std::mem::replace(&mut program.in_finally, true);
                program.statements = 1;
                program.block(0);
                program.in_finally = outer;
            }
            program.line("}");
        }
        let text = format!(
            "    public static function {}({}): Iterator<{}> {{\n{}}}\n\n",
            function.name,
            written.join(", "),
            elem.name(),
            leave(program)
        );
        self.made.push(Made { function, loud });
        text
    }

    /// One part of a generator's body. Its variables end with it.
    fn part(&self, program: &mut Program<'_>, elem: Ty, own: &str, loud: bool) {
        match program.draw.pick(12) {
            0 => yielded(program, elem, own),
            1 | 2 => changed(program, elem, own),
            3 | 4 => entries(program, elem, own),
            5 => {
                let at = program.fresh("$i");
                let scope = program.vars.len();
                program.line(&format!("for (int {at} = 0; {at} < 3; {at}++) {{"));
                program.declare(&at, Ty::Int, false);
                yielded(program, elem, own);
                between(program);
                program.line("}");
                program.vars.truncate(scope);
            }
            6..=8 => self.passed_on(program, elem, own, loud),
            9 => {
                let when = program.expr(Ty::Bool, DEPTH);
                program.line(&format!("if ({when}) {{"));
                yielded(program, elem, own);
                if program.draw.pick(2) == 1 {
                    program.line("return;");
                }
                program.line("}");
            }
            10 => caught(program, elem, own),
            _ => switched(program, elem, own),
        }
    }

    /// A loop that yields the values of another iterator, the first
    /// [`DRAINED`] of them.
    fn passed_on(&self, program: &mut Program<'_>, elem: Ty, own: &str, loud: bool) {
        let made = self.made(program, |made| {
            made.function.returns == elem && (loud || !made.loud)
        });
        let call = made.and_then(|made| call_of(program, made, DEPTH));
        let held = self.held.iter().find(|held| held.elem == elem);
        let of = match (call, held) {
            (Some(call), Some(held)) if program.draw.rarely(3) => program
                .var(|var| var.ty == held.ty)
                .map_or(call, |var| var.name),
            (Some(call), _) => call,
            (None, Some(held)) => self.iterator(program, *held, DEPTH),
            (None, None) => return changed(program, elem, own),
        };
        let scope = program.vars.len();
        let count = program.fresh("$n");
        let value = program.fresh("$v");
        program.line(&format!(
            "int {count} = 0;\nforeach ({of} as {} {value}) {{\n{count}++;\n\
             if ({count} > {DRAINED}) {{ break; }}",
            elem.name()
        ));
        program.declare(&value, elem, true);
        program.line(&format!("yield {value};"));
        between(program);
        program.line("}");
        program.vars.truncate(scope);
    }

    /// A quiet iterator of the type of `held`.
    fn iterator(&self, program: &mut Program<'_>, held: Held, depth: usize) -> String {
        let below = depth.saturating_sub(1);
        match program.draw.pick(8) {
            0 => program.leaf(held.ty),
            1 => {
                let array = program.expr(held.array, below);
                format!("GLib::over{:?}({array})", held.elem)
            }
            2 if held.elem == Ty::Int => {
                let last = program.expr(Ty::Int, below);
                format!("GLib::steps({last})")
            }
            2 if held.elem == Ty::Str => {
                let of = program.leaf(Ty::Added(&BAG));
                format!("{of}->iterate()")
            }
            _ => self
                .made(program, |made| {
                    made.function.returns == held.elem && !made.loud
                })
                .and_then(|made| call_of(program, made, below))
                .unwrap_or_else(|| program.leaf(held.ty)),
        }
    }

    fn first(&self, program: &mut Program<'_>, held: Held, depth: usize) -> String {
        let of = self.iterator(program, held, depth);
        let other = program.expr(held.elem, depth);
        format!("GLib::first{:?}({of}, {other})", held.elem)
    }

    fn peeked(&self, program: &mut Program<'_>, depth: usize) -> String {
        let held = self.held(program);
        let of = self.iterator(program, held, depth);
        format!("GLib::peek{:?}({of})", held.elem)
    }

    fn text(&self, program: &mut Program<'_>, depth: usize) -> String {
        match program.draw.pick(6) {
            0 => self.peeked(program, depth),
            1 => self.first(program, HELD[1], depth),
            2 => {
                let held = self.held(program);
                let one = self.iterator(program, held, depth);
                let two = self.iterator(program, held, depth);
                format!("GLib::pair{:?}({one}, {two})", held.elem)
            }
            3 => {
                let of = program.expr(Ty::Added(&BAG), depth);
                format!("GBag::show({of})")
            }
            _ => {
                // The generator has the only reference to the array when its
                // first step runs.
                let held = self.held(program);
                let array = held.array;
                let var = if program.closures > 0 {
                    None
                } else {
                    program.var(|var| var.ty == array && var.writable && var.is_local())
                };
                let Some(Var { name, .. }) = var else {
                    let of = self.iterator(program, held, depth);
                    let later = program.expr(Ty::Str, depth);
                    return format!("GLib::late{:?}({of}, {later})", held.elem);
                };
                format!(
                    "GLib::late{elem:?}(GLib::over{elem:?}({name}), Lib::wipe{array:?}(inout {name}))",
                    elem = held.elem
                )
            }
        }
    }

    /// `Core\Arr::from` over a generator whose values are the elements of the
    /// array type `ty`.
    fn collected(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        let elem = ty.elem()?;
        if ty.name() != format!("array<{}>", elem.name()) {
            return None;
        }
        let made = self.made(program, |made| made.function.returns == elem);
        let of = match made.and_then(|made| call_of(program, made, depth)) {
            Some(call) => call,
            None => {
                let held = *self.held.iter().find(|held| held.elem == elem)?;
                self.iterator(program, held, depth)
            }
        };
        Some(format!("Core\\Arr::from({of})"))
    }

    /// A generator made of an array whose variable is then written, so the
    /// generator alone has the array when it runs.
    fn last_reference(&self, program: &mut Program<'_>) {
        let held = self.held(program);
        let Some(var) = program.var(|var| var.ty == held.array && var.writable) else {
            return program.local(held.ty, DEPTH);
        };
        let name = program.fresh("$g");
        let elem = held.elem;
        let next = program.placed(held.array, DEPTH);
        program.line(&format!(
            "{} {name} = GLib::over{elem:?}({of});\n\
             echo GLib::peek{elem:?}({name}), \"\\n\";\n{of} = {next};",
            held.ty.name(),
            of = var.name
        ));
        program.cut(&var.name, held.array);
        program.line(&format!("echo GLib::late{elem:?}({name}, \"-\"), \"\\n\";"));
        program.declare(&name, held.ty, true);
    }

    /// A variable with a suspended generator that gets a new one, twice. The
    /// last one never starts, so its end prints nothing.
    fn replaced(&self, program: &mut Program<'_>) {
        let Some(made) = self.made(program, |made| made.loud) else {
            return self.last_reference(program);
        };
        let elem = made.function.returns;
        let (Some(one), Some(two), Some(last)) = (
            call_of(program, made, 1),
            call_of(program, made, 1),
            call_of(program, made, 1),
        ) else {
            return;
        };
        let name = program.fresh("$g");
        let shown = elem.shown(&format!("{name}->current()"));
        let step = format!("if ({name}->advance()) {{ echo {shown}, \"\\n\"; }}");
        program.line(&format!(
            "Iterator<{}> {name} = {one};\n{step}\n{name} = {two};\necho \"new\\n\";\n{step}\n{step}\n\
             {name} = {last};\necho \"last\\n\";",
            elem.name()
        ));
    }

    /// Two iterators of one type, one step of each in turn. The second is behind
    /// the first, unless both variables have one object.
    fn side_by_side(&self, program: &mut Program<'_>) {
        let held = self.held(program);
        let one = self.iterator(program, held, DEPTH);
        let two = if program.draw.pick(2) == 0 {
            one.clone()
        } else {
            self.iterator(program, held, DEPTH)
        };
        let (left, right) = (program.fresh("$g"), program.fresh("$g"));
        let at = program.fresh("$i");
        let (ty, elem) = (held.ty.name(), held.elem);
        program.line(&format!(
            "{ty} {left} = {one};\n{ty} {right} = {two};\n\
             for (int {at} = 0; {at} < 3; {at}++) {{\necho GLib::peek{elem:?}({left}), \" \";\n\
             if ({at} != 1) {{ echo GLib::peek{elem:?}({right}), \"\\n\"; }}\n}}"
        ));
        program.declare(&left, held.ty, true);
        program.declare(&right, held.ty, true);
    }

    /// A loud generator passed straight to a function, which has the only
    /// reference. So the `finally` runs before the function returns.
    fn moved(&self, program: &mut Program<'_>) {
        let made = self.made(program, |made| {
            made.loud
                && self
                    .held
                    .iter()
                    .any(|held| held.elem == made.function.returns)
        });
        let Some((made, call)) =
            made.and_then(|made| call_of(program, made, 1).map(|call| (made, call)))
        else {
            return self.side_by_side(program);
        };
        let elem = made.function.returns;
        program.line(&format!(
            "echo GLib::peek{elem:?}({call}), \"\\n\";\necho \"moved\\n\";"
        ));
    }

    /// A `foreach` over a quiet iterator.
    fn walked(&self, program: &mut Program<'_>, nested: usize) {
        let held = self.held(program);
        let of = self.iterator(program, held, DEPTH);
        let scope = program.vars.len();
        let value = program.fresh("$v");
        program.line(&format!(
            "foreach ({of} as {} {value}) {{",
            held.elem.name()
        ));
        program.declare(&value, held.elem, true);
        program.repeat(nested);
        program.line("}");
        program.vars.truncate(scope);
    }

    /// An iterator in a variable, driven by `advance` and `current`. The body
    /// may not write the variable, because a new iterator in each round would
    /// never end.
    fn driven(&self, program: &mut Program<'_>, nested: usize) {
        let held = self.held(program);
        let of = self.iterator(program, held, DEPTH);
        let scope = program.vars.len();
        let name = program.fresh("$g");
        let value = program.fresh("$v");
        program.line(&format!(
            "{} {name} = {of};\nwhile ({name}->advance()) {{\n{} {value} = {name}->current();",
            held.ty.name(),
            held.elem.name()
        ));
        program.declare(&name, held.ty, false);
        program.declare(&value, held.elem, true);
        program.repeat(nested);
        program.line("}");
        program.vars.truncate(scope);
        program.declare(&name, held.ty, true);
    }

    /// A loop over any generator that a `break` or a throw leaves early.
    fn abandoned(&self, program: &mut Program<'_>, nested: usize) {
        let Some(made) = self.made(program, |_| true) else {
            return self.walked(program, nested);
        };
        let Some(call) = call_of(program, made, DEPTH) else {
            return;
        };
        let elem = made.function.returns;
        let thrown = program.draw.rarely(3);
        let out = if thrown {
            "throw new LogicError(\"gone\");"
        } else {
            "break;"
        };
        let after = program.draw.one(&["1", "2", "3"]);
        let scope = program.vars.len();
        let count = program.fresh("$n");
        let value = program.fresh("$v");
        if thrown {
            program.line("try {");
        }
        program.line(&format!(
            "int {count} = 0;\nforeach ({call} as {} {value}) {{\n{count}++;\necho {}, \"\\n\";",
            elem.name(),
            elem.shown(&value)
        ));
        program.declare(&value, elem, true);
        program.repeat(nested);
        program.line(&format!("if ({count} >= {after}) {{ {out} }}\n}}"));
        program.vars.truncate(scope);
        if thrown {
            program.catch("LogicError");
            program.line("}");
        }
    }

    /// A loop over a `GBag`, with keys where it has them, whose body can change
    /// the property the loop reads.
    fn over_bag(&self, program: &mut Program<'_>, nested: usize) {
        let items = program.placed(Ty::Strs, DEPTH);
        let name = program.fresh("$b");
        let value = program.fresh("$v");
        program.line(&format!("GBag {name} = new GBag({items});"));
        program.declare(&name, Ty::Added(&BAG), true);
        let own = format!("{name}->items");
        program.declare(&own, Ty::Strs, true);
        let scope = program.vars.len();
        if self.keyed && program.draw.pick(2) == 1 {
            let key = program.fresh("$k");
            program.line(&format!(
                "foreach ({name} as string {key} => string {value}) {{"
            ));
            program.declare(&key, Ty::Str, true);
        } else {
            program.line(&format!("foreach ({name} as string {value}) {{"));
        }
        program.declare(&value, Ty::Str, true);
        program.repeat(nested);
        program.line("}");
        program.vars.truncate(scope);
        program.cut(&own, Ty::Strs);
    }
}

/// A call of `made` with drawn arguments.
fn call_of(program: &mut Program<'_>, made: &Made, depth: usize) -> Option<String> {
    let args = program.args_of(&made.function, depth)?;
    Some(format!("GMake::{}({args})", made.function.name))
}
