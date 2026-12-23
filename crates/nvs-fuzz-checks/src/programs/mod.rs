//! The program fuzzer: whole typed programs, each run with every lowering
//! switch on and with every one off.
//!
//! A lowering switch chooses how a program is compiled and never what it does.
//! So [`programs`] draws a program from its input, runs it both ways, and fails
//! on any difference in status, output or uncaught error. The run with every
//! switch off is the reference: it moves and lends no value
//! (`nvs_ir::lower::without_in_place`) and compiles every form as written
//! (`nvs_ir::lower::without_cheaper_forms`). Only when the two differ are the
//! mixed runs made, which name the switch.
//!
//! **No run leaks.** Each compiled program runs twice, and the second run must
//! end with the thread's live bytes where it started. The first run makes what
//! a thread makes once. A program with tasks is left to the sanitizer, because
//! a scheduler keeps its stacks for the next one.
//!
//! **The generator is typed.** A [`Program`] has each variable in scope with its
//! [`Ty`], and `values.rs` draws an expression for a wanted type. `flow.rs`
//! draws the statements and the functions. So every program type-checks, and
//! one the checker refuses is a bug in the generator, which fails the check too.
//!
//! **Every program ends.** Loops have constant bounds. A generated function
//! starts with `Lib::spent()`, which counts the calls of the whole program and
//! ends each one early past [`CALLS`], and a recursive one takes a depth
//! argument. A variable written in a loop or in a function is cut back once it
//! is long (`Lib::long`), so no value doubles until the memory is gone.
//!
//! **Every program is repeatable.** It reads no clock, random source,
//! environment, file or network. It prints every variable in scope at its end
//! and in each `catch`. A function prints its own only in half the cases,
//! because a print keeps a variable alive and a value is moved only out of a
//! variable nothing reads again.
//!
//! **Memory:** both compiled units of one program, one after the other, and the
//! output of each run.

mod callables;
mod classes;
mod enums;
mod flow;
mod forms;
mod generators;
mod observers;
mod project;
mod replacers;
mod tasks;
mod values;

use std::cell::Cell;
use std::fmt::Write as _;
use std::rc::Rc;

pub use project::{Edit, Project};

/// How many calls of generated functions one program makes before each further
/// one returns at once.
const CALLS: usize = 200;

/// The check: draws a program from `data`, runs it with every lowering switch
/// on and with every one off, and panics when the two runs differ.
pub fn programs(data: &[u8]) {
    agrees(&program(data));
}

/// [`programs`] over the program `text`, for a program cut down by hand.
pub fn agrees(text: &str) {
    let reference = run(text, Switches::OFF);
    // An uncaught throw and an `exit` are results like any other. A `FATAL` is
    // a limit reached or a fault contained, and no generated program has a
    // cause for one.
    assert!(
        [nvs_runtime::OK, nvs_runtime::THROWN, nvs_runtime::EXITED].contains(&reference.status),
        "this program did not end normally:\n{text}\n{reference:#?}"
    );
    let second = run(text, Switches::ON);
    if second == reference {
        return;
    }
    let mut differs = Vec::new();
    for (name, switches) in [
        (
            "in-place changes",
            Switches {
                in_place: true,
                cheaper_forms: false,
            },
        ),
        (
            "cheaper forms",
            Switches {
                in_place: false,
                cheaper_forms: true,
            },
        ),
    ] {
        if run(text, switches) != reference {
            differs.push(name);
        }
    }
    let cause = if differs.is_empty() {
        "only both switches together".to_owned()
    } else {
        differs.join(" and ")
    };
    panic!(
        "this program runs differently with {cause}:\n{text}\n\
         --- every switch off ---\n{reference:#?}\n--- every switch on ---\n{second:#?}"
    );
}

/// Which of the lowering's switches are on for one run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Switches {
    /// The ownership pass, off in `nvs_ir::lower::without_in_place`.
    pub(crate) in_place: bool,
    /// The table of cheaper forms, off in
    /// `nvs_ir::lower::without_cheaper_forms`.
    pub(crate) cheaper_forms: bool,
}

impl Switches {
    /// The compiler as every command runs it.
    pub(crate) const ON: Self = Self {
        in_place: true,
        cheaper_forms: true,
    };
    /// The reference: every switch off.
    pub(crate) const OFF: Self = Self {
        in_place: false,
        cheaper_forms: false,
    };
}

/// What one run of a program gave.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Ran {
    pub(crate) status: i32,
    pub(crate) output: String,
    /// The class, message and frames of the error that ended the program.
    pub(crate) uncaught: Option<String>,
}

/// Compiles `text` with `switches`, runs its script on a buffered context, and
/// gives what came of it.
///
/// # Panics
///
/// When `text` does not type-check or fails code generation. The caller's
/// generator wrote it, so either is a bug. And when its second run leaks.
pub(crate) fn run(text: &str, switches: Switches) -> Ran {
    let lower = || crate::compile::lower_source(text);
    let lowered = match (switches.in_place, switches.cheaper_forms) {
        (true, true) => lower(),
        (false, true) => nvs_ir::lower::without_in_place(lower),
        (true, false) => nvs_ir::lower::without_cheaper_forms(lower),
        (false, false) => {
            nvs_ir::lower::without_in_place(|| nvs_ir::lower::without_cheaper_forms(lower))
        }
    };
    let program = lowered.unwrap_or_else(|first| {
        panic!("the generator wrote a program that does not check: {first}\n{text}")
    });
    let unit = crate::compile::on_one_thread(&program).unwrap_or_else(|error| {
        panic!("a generated program failed code generation: {error}\n{text}")
    });
    let unit = Rc::new(unit);
    let (status, mut ctx) = if text.contains("Core\\Task") {
        on_a_scheduler(&unit)
    } else {
        let once = || {
            let mut ctx = nvs_runtime::Ctx::buffered();
            script(&unit, &mut ctx);
        };
        once();
        let before = nvs_runtime::budget::thread_live_bytes();
        once();
        let leaked = nvs_runtime::budget::thread_live_bytes() - before;
        assert!(
            leaked == 0,
            "this program leaks {leaked} bytes in each run, with {switches:?}:\n{text}"
        );
        let mut ctx = nvs_runtime::Ctx::buffered();
        (script(&unit, &mut ctx), Box::new(ctx))
    };
    let uncaught = (status != nvs_runtime::OK && status != nvs_runtime::EXITED).then(|| {
        let thrown = ctx.take_thrown();
        format!("{:?}", nvs_runtime::floor::uncaught(&thrown))
    });
    let output = ctx.take_buffered_output().unwrap_or_default();
    drop(ctx);
    drop(unit);
    Ran {
        status,
        output: String::from_utf8_lossy(&output).into_owned(),
        uncaught,
    }
}

/// Runs the script of `unit` on `ctx`, and gives its status.
fn script(unit: &nvs_codegen::Unit, ctx: &mut nvs_runtime::Ctx) -> i32 {
    unit.install_in(ctx);
    let entry = unit.script().expect("the script frame was compiled");
    match entry.call(ctx) {
        Ok(_) => nvs_runtime::OK,
        Err(status) => status,
    }
}

/// [`script`] as the root task of a scheduler of its own, for a program that
/// starts tasks. Every other program runs without one, which needs no reactor.
fn on_a_scheduler(unit: &Rc<nvs_codegen::Unit>) -> (i32, Box<nvs_runtime::Ctx>) {
    let mut sched = nvs_host::Scheduler::new();
    let _installed =
        nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
    let status = Rc::new(Cell::new(None));
    let root = {
        let (unit, status) = (Rc::clone(unit), Rc::clone(&status));
        sched.spawn(
            nvs_runtime::Ctx::buffered(),
            nvs_runtime::TaskRoot::Request,
            move |ctx| status.set(Some(script(&unit, ctx))),
        )
    };
    nvs_host::run_until_idle(&mut sched).expect("the loop failed");
    let finished = sched
        .take_finished()
        .into_iter()
        .find(|finished| finished.id == root)
        .expect("every task of a generated program ends");
    if let Err(panic) = finished.outcome {
        panic!("a generated program's task panicked: {panic:?}");
    }
    let status = status.get().expect("the script ran to its end");
    (status, finished.ctx)
}

/// Reads choices from the input, one byte each. An input that is used up
/// gives 0 for every later choice, so every input is a program. A caller
/// therefore puts the choice that draws nothing further first.
pub(crate) struct Draw<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Draw<'a> {
    pub(crate) const fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    /// Whether every byte of the input was read.
    pub(crate) const fn is_used_up(&self) -> bool {
        self.at >= self.data.len()
    }

    /// A number below `n`.
    pub(crate) fn pick(&mut self, n: usize) -> usize {
        let byte = self.data.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        usize::from(byte) % n
    }

    /// One of `options`.
    pub(crate) fn one<'s>(&mut self, options: &[&'s str]) -> &'s str {
        options[self.pick(options.len())]
    }

    /// True for one choice in `n`, and never for an input that is used up.
    fn rarely(&mut self, n: usize) -> bool {
        self.pick(n) == n - 1
    }
}

/// The types a generated variable, parameter or expression has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ty {
    Int,
    Float,
    Bool,
    Str,
    MaybeInt,
    MaybeStr,
    IntOrStr,
    Ints,
    Floats,
    Strs,
    MaybeStrs,
    Rows,
    TextRows,
    /// A type a [`Family`] adds.
    Added(&'static Added),
}

/// A type a [`Family`] adds, as a `static` of its file. The name is fixed and
/// what the type declares is drawn, so a file has one `static` for each class it
/// may write.
#[derive(Debug, PartialEq, Eq)]
struct Added {
    /// The type as a program writes it.
    name: &'static str,
    /// An expression whose own type is exactly this one, and which reads no
    /// variable. It must not throw.
    constant: &'static str,
    /// The element type of an array with `string` and `int` keys. The generator
    /// then reads and writes its elements and loops over it. `None` for every
    /// other type, an array with other keys included.
    elem: Option<Ty>,
    /// An expression that gives a value for `echo`, with `@` for the value. It
    /// evaluates `@` once, and prints no identity and no address.
    shown: &'static str,
    /// Whether a value can become longer each time a statement writes it. The
    /// generator then measures `shown` and cuts the value back.
    grows: bool,
}

impl Ty {
    const ALL: [Self; 13] = [
        Self::Int,
        Self::Str,
        Self::Strs,
        Self::Ints,
        Self::Rows,
        Self::TextRows,
        Self::Bool,
        Self::Float,
        Self::MaybeInt,
        Self::MaybeStr,
        Self::IntOrStr,
        Self::Floats,
        Self::MaybeStrs,
    ];

    const ARRAYS: [Self; 6] = [
        Self::Strs,
        Self::Ints,
        Self::TextRows,
        Self::Rows,
        Self::MaybeStrs,
        Self::Floats,
    ];

    /// The type as a program writes it.
    const fn name(self) -> &'static str {
        match self {
            Self::Int => "int",
            Self::Float => "float",
            Self::Bool => "bool",
            Self::Str => "string",
            Self::MaybeInt => "?int",
            Self::MaybeStr => "?string",
            Self::IntOrStr => "int|string",
            Self::Ints => "array<int>",
            Self::Floats => "array<float>",
            Self::Strs => "array<string>",
            Self::MaybeStrs => "array<?string>",
            Self::Rows => "array<array<int>>",
            Self::TextRows => "array<array<string>>",
            Self::Added(added) => added.name,
        }
    }

    /// The element type of an array.
    const fn elem(self) -> Option<Self> {
        match self {
            Self::Ints => Some(Self::Int),
            Self::Floats => Some(Self::Float),
            Self::Strs => Some(Self::Str),
            Self::MaybeStrs => Some(Self::MaybeStr),
            Self::Rows => Some(Self::Ints),
            Self::TextRows => Some(Self::Strs),
            Self::Added(added) => added.elem,
            _ => None,
        }
    }

    /// A constant of the type, for a place where nothing may be drawn.
    const fn constant(self) -> &'static str {
        match self {
            Self::Int | Self::MaybeInt | Self::IntOrStr => "7",
            Self::Float => "0.5",
            Self::Bool => "false",
            Self::Str | Self::MaybeStr => "\"r\"",
            Self::Ints => "[4]",
            Self::Floats => "[0.25]",
            Self::Strs | Self::MaybeStrs => "[\"r\"]",
            Self::Rows => "[\"k\" => [4]]",
            Self::TextRows => "[\"k\" => [\"r\"]]",
            Self::Added(added) => added.constant,
        }
    }

    /// The text that prints `value`, an expression of the type.
    fn shown(self, value: &str) -> String {
        match self {
            Self::Added(added) => added.shown.replace('@', value),
            _ => format!("Core\\Json::encode({value})"),
        }
    }

    /// Whether a value can become longer each time a statement writes it.
    const fn grows(self) -> bool {
        match self {
            Self::Added(added) => added.grows,
            Self::Str | Self::MaybeStr | Self::IntOrStr => true,
            _ => self.elem().is_some(),
        }
    }
}

/// A variable in scope.
#[derive(Clone, Debug)]
struct Var {
    /// As a program reads it: `$v3`, or `Store::$ints`.
    name: String,
    ty: Ty,
    /// Whether a statement may write it. A loop's counter and a `depth`
    /// argument may not be, since each bounds something.
    writable: bool,
}

impl Var {
    /// Whether an `inout` parameter and an `inout` loop take it: a variable, and
    /// no static property and no property.
    fn is_local(&self) -> bool {
        self.name.starts_with('$') && !self.name.contains("->")
    }
}

/// How a parameter takes its argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Plain,
    Inout,
    Default,
    /// The rest of the arguments, each of the element type of the parameter's
    /// type.
    Variadic,
}

#[derive(Clone, Debug)]
struct Param {
    /// Without its `$`.
    name: String,
    ty: Ty,
    mode: Mode,
}

/// A generated function, as a call of it needs it. [`Program::functions`] has
/// those of the class `Fns` alone. A [`Family`] keeps its own.
#[derive(Clone, Debug)]
struct Function {
    name: String,
    params: Vec<Param>,
    returns: Ty,
    /// Whether it takes `int $depth` first and calls itself.
    recursive: bool,
}

/// One file's constructs: what it declares, and the statements and expressions
/// it adds to every body.
///
/// Each program has about half of the families. Their declarations are drawn
/// first, in the order of [`families`], so a family may use the types of an
/// earlier one through [`Program::ty`], and no body it declares calls a function
/// of `Fns`. **A declared body calls only what was declared before it**, itself
/// excepted where a depth bounds it. So every program ends.
trait Family {
    /// Draws the declarations, and gives their text. It adds each type with
    /// [`Program::add_type`], once a body may use it.
    ///
    /// [`Program::method`] writes a method with a drawn body.
    fn declare(&mut self, program: &mut Program<'_>) -> String;

    /// Writes one statement with [`Program::line`]. It writes a block, with
    /// [`Program::block`] and `nested - 1`, only where `nested` is above 0.
    fn statement(&self, program: &mut Program<'_>, nested: usize);

    /// An expression whose own type is exactly `ty`, or `None` where the family
    /// has none. It is in parentheses unless it is a call, a read or a literal.
    /// Where [`Program::closures`] is above 0 it writes no variable.
    fn expr(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String>;
}

/// Where [`families`] has the classes.
const CLASSES: usize = 1;

/// A new state of every family, in the order they declare.
fn families() -> [Box<dyn Family>; 8] {
    [
        Box::new(enums::Enums::default()),
        Box::new(classes::Classes::default()),
        Box::new(callables::Callables::default()),
        Box::new(generators::Generators::default()),
        Box::new(tasks::Tasks::default()),
        Box::new(forms::Forms::default()),
        Box::new(observers::Observers),
        Box::new(replacers::Replacers),
    ]
}

/// The program being drawn.
struct Program<'a> {
    draw: Draw<'a>,
    /// The families this program has, each after its declarations.
    families: Vec<Rc<dyn Family>>,
    /// The types those families added.
    added: Vec<Ty>,
    vars: Vec<Var>,
    functions: Vec<Function>,
    /// The function being written, or `None` in the script.
    current: Option<Function>,
    /// The number the next name gets. Every name in a program is unique.
    next: usize,
    /// Loops around the statement being written that `break` may leave.
    loops: usize,
    /// Loops around the statement, those outside a `finally` included.
    repeated: usize,
    /// Whether the statement is in a `finally`, which `return` may not leave.
    in_finally: bool,
    /// Anonymous functions around the expression. A write in one would change
    /// its own copy, so none is drawn there.
    closures: usize,
    /// Statements the body being written may still have.
    statements: usize,
    out: String,
    /// Every function [`Program::method`] wrote, in order.
    written: Vec<Function>,
    /// The bytes that draw `CKin`, the class a project adds. `None` in a
    /// program of one file, which has no such class.
    kin: Option<&'a [u8]>,
    /// The text of `CKin`, once `classes.rs` declared.
    kin_text: String,
    /// The function this program has another body for.
    redrawn: Option<Redrawn<'a>>,
}

/// A function an edit of a project changes.
#[derive(Clone, Debug)]
struct Redrawn<'a> {
    name: String,
    /// Whether the edit also adds a parameter with a default, which no call
    /// passes.
    longer: bool,
    /// The bytes that draw the new body.
    data: &'a [u8],
}

/// The parts of a drawn program.
struct Parts {
    /// The prelude, from its `<?nvs`, and the declarations of the families.
    declared: String,
    /// The class `Fns`.
    functions: String,
    script: String,
}

impl Parts {
    /// The program as one file.
    fn text(&self) -> String {
        format!("{}\n{}\n{}", self.declared, self.functions, self.script)
    }
}

/// The program `data` draws, as one file: the fixed classes, the generated
/// functions, and the script.
#[must_use]
pub fn program(data: &[u8]) -> String {
    Program::new(data).parts().text()
}

impl<'a> Program<'a> {
    const fn new(data: &'a [u8]) -> Self {
        Self {
            draw: Draw::new(data),
            families: Vec::new(),
            added: Vec::new(),
            vars: Vec::new(),
            functions: Vec::new(),
            current: None,
            next: 0,
            loops: 0,
            repeated: 0,
            in_finally: false,
            closures: 0,
            statements: 0,
            out: String::new(),
            written: Vec::new(),
            kin: None,
            kin_text: String::new(),
            redrawn: None,
        }
    }

    /// Draws the declarations, the functions and the script. A project always
    /// has the classes.
    fn parts(&mut self) -> Parts {
        let mut declared = prelude();
        for (at, mut family) in families().into_iter().enumerate() {
            let drawn = self.draw.pick(2) == 1;
            if drawn || (self.kin.is_some() && at == CLASSES) {
                declared.push_str(&family.declare(self));
                self.families.push(Rc::from(family));
            }
        }
        let functions = self.fns();
        let script = self.script();
        Parts {
            declared,
            functions,
            script,
        }
    }

    /// The class `Fns`, with new functions.
    fn fns(&mut self) -> String {
        self.functions.clear();
        let functions = self.functions();
        format!("final class Fns {{\n{functions}}}\n")
    }

    /// What `draw` gives when it draws from `data`. The program draws on
    /// afterwards as if nothing had been drawn, so all that follows is the same.
    fn aside<T>(&mut self, data: &'a [u8], draw: impl FnOnce(&mut Self) -> T) -> T {
        let outer = std::mem::replace(&mut self.draw, Draw::new(data));
        let next = self.next;
        let given = draw(self);
        self.next = next;
        self.draw = outer;
        given
    }

    /// `function` as this program declares it: with the parameter an edit adds.
    fn declared(&self, function: &Function) -> Function {
        let mut function = function.clone();
        if self
            .redrawn
            .as_ref()
            .is_some_and(|redrawn| redrawn.longer && redrawn.name == function.name)
        {
            function.params.push(Param {
                name: "pAdded".to_owned(),
                ty: Ty::Str,
                mode: Mode::Default,
            });
        }
        function
    }
}

/// The static properties every body of a program can read and write, so a
/// called function can change a value its caller is still reading.
const STATICS: [(&str, Ty); 4] = [
    ("Store::$text", Ty::Str),
    ("Store::$strs", Ty::Strs),
    ("Store::$ints", Ty::Ints),
    ("Store::$texts", Ty::TextRows),
];

/// The classes every program starts with. `Lib` has, for each array type, a
/// function that gives its argument back (`of…`, which gives a literal its
/// type), one that frees its own argument (`drain…`), one that frees its
/// caller's (`wipe…`), and one that reads its first argument after its second
/// was made (`pair…`). The two that free fill new arrays afterwards, so a value
/// read too late reads something else.
fn prelude() -> String {
    let mut text = String::from(
        r#"<?nvs
final class Store {
    public static string $text = "st";
    public static array<string> $strs = ["k" => "s0", "s1"];
    public static array<int> $ints = [1, 2, "k" => 3];
    public static array<array<string>> $texts = ["k" => ["t0"], ["t1", "t2"]];
}

final class Lib {
    private static int $calls = 0;

    public static function spent(): bool {
        Lib::$calls = Lib::$calls + 1;
"#,
    );
    let _ = writeln!(text, "        return Lib::$calls > {CALLS};\n    }}");
    text.push_str(
        r#"
    public static function long(mixed $v): bool {
        return Core\Str::length(Core\Json::encode($v)) > 300;
    }

    public static function fill(string $c): int {
        array<string> $fill = [];
        for (int $i = 0; $i < 6; $i++) { $fill[] = Core\Str::repeat($c, 24); }
        return Core\Arr::count($fill) as int;
    }

    public static function bump(inout int $a): int {
        $a = $a ^ 5;
        return $a;
    }

    public static function pairStr(string $a, string $b): string {
        return $a . "/" . $b;
    }

    public static function wipeStr(inout string $a): string {
        $a = "";
        return "w" . (Lib::fill("w") as string);
    }
"#,
    );
    for ty in Ty::ARRAYS {
        let name = ty.name();
        let _ = write!(
            text,
            r#"
    public static function of{ty:?}({name} $a): {name} {{
        return $a;
    }}

    public static function drain{ty:?}({name} $a): string {{
        $a = [];
        return "d" . (Lib::fill("d") as string);
    }}

    public static function wipe{ty:?}(inout {name} $a): string {{
        $a = [];
        return "w" . (Lib::fill("w") as string);
    }}

    public static function pair{ty:?}({name} $a, string $b): string {{
        return Core\Json::encode($a) . "/" . $b;
    }}
"#
        );
    }
    for (name, ty) in STATICS {
        let empty = if ty == Ty::Str { "\"\"" } else { "[]" };
        let _ = write!(
            text,
            r#"
    public static function free{ty:?}(): string {{
        {name} = {empty};
        return "f" . (Lib::fill("f") as string);
    }}
"#
        );
    }
    text.push_str("}\n");
    text
}

impl Program<'_> {
    /// A new name, unique in the program: `prefix` and a number.
    fn fresh(&mut self, prefix: &str) -> String {
        let name = format!("{prefix}{}", self.next);
        self.next += 1;
        name
    }

    /// Adds a type of a family, which every later declaration, function and
    /// statement may then draw.
    fn add_type(&mut self, added: &'static Added) {
        self.added.push(Ty::Added(added));
    }

    /// One of the program's families.
    fn family(&mut self) -> Option<Rc<dyn Family>> {
        if self.families.is_empty() {
            return None;
        }
        let at = self.draw.pick(self.families.len());
        Some(Rc::clone(&self.families[at]))
    }

    /// Adds a variable to the scope.
    fn declare(&mut self, name: &str, ty: Ty, writable: bool) {
        self.vars.push(Var {
            name: name.to_owned(),
            ty,
            writable,
        });
    }

    /// One variable in scope that `wanted` takes, the latest ones first.
    fn var(&mut self, wanted: impl Fn(&Var) -> bool) -> Option<Var> {
        let fitting: Vec<&Var> = self.vars.iter().rev().filter(|var| wanted(var)).collect();
        if fitting.is_empty() {
            return None;
        }
        let at = self.draw.pick(fitting.len());
        Some(fitting[at].clone())
    }

    /// One variable of `ty` that the expression being drawn may write.
    fn target(&mut self, ty: Ty) -> Option<Var> {
        if self.closures > 0 {
            return None;
        }
        self.var(|var| var.ty == ty && var.writable)
    }

    /// Writes one line of the body.
    fn line(&mut self, text: &str) {
        self.out.push_str(text);
        self.out.push('\n');
    }

    /// Prints every variable in scope.
    fn print_scope(&mut self) {
        for at in 0..self.vars.len() {
            let Var { name, ty, .. } = self.vars[at].clone();
            let shown = ty.shown(&name);
            self.line(&format!("echo '{name}=', {shown}, \"\\n\";"));
        }
    }
}

/// The input bytes of the fixed seed `seed`: a SplitMix64 stream, so every
/// run of a test draws the same programs.
pub(crate) fn input(seed: u64, bytes: usize) -> Vec<u8> {
    let mut state = seed;
    (0..bytes.div_ceil(8))
        .flat_map(|_| {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            (z ^ (z >> 31)).to_le_bytes()
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::Switches;
    use super::input;

    /// How many fixed seeds a test compiles and runs a program from.
    const SEEDS: u64 = 48;

    /// How many fixed seeds the tests of the front end alone draw from.
    const DRAWN: u64 = 384;

    /// Runs `check` over the seeds `0..seeds` on four threads, and fails with
    /// every seed that panicked and its message.
    fn every_seed(seeds: u64, check: fn(u64)) {
        let mut failed: Vec<(u64, String)> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..4)
                .map(|worker| {
                    scope.spawn(move || {
                        (worker..seeds)
                            .step_by(4)
                            .filter_map(|seed| {
                                let cause = std::panic::catch_unwind(|| check(seed)).err()?;
                                Some((seed, crate::tests::message(&*cause).to_owned()))
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().expect("each check's panic is caught"))
                .collect()
        });
        failed.sort();
        assert!(
            failed.is_empty(),
            "{} of {seeds} seeds fail:\n{}",
            failed.len(),
            failed
                .iter()
                .map(|(seed, why)| format!("seed {seed}: {why}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "compiles and runs machine code, which Miri cannot")]
    fn generated_programs_agree_across_the_lowering_switches() {
        super::programs(&[]);
        every_seed(SEEDS, |seed| super::programs(&input(seed, 1024)));
    }

    /// Every input a search of `programs` saved. They stay out of the table in
    /// `crate::tests`, because each runs the whole compiler twice.
    #[test]
    #[cfg_attr(miri, ignore = "compiles and runs machine code, which Miri cannot")]
    fn generated_programs_of_saved_inputs_pass() {
        let saved = crate::tests::seeds("programs").len();
        assert!(saved > 0, "no seed was found under fuzz/seeds/programs/");
        every_seed(saved as u64, |at| {
            let at = usize::try_from(at).expect("far fewer seeds than usize::MAX");
            let seed = &crate::tests::seeds("programs")[at];
            let data = std::fs::read(seed)
                .unwrap_or_else(|why| panic!("{} is readable: {why}", seed.display()));
            super::programs(&data);
        });
    }

    /// The front end alone, so it draws more programs than the test above runs.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "checks hundreds of whole programs, which Miri takes hours for"
    )]
    fn generated_programs_all_type_check() {
        every_seed(DRAWN, |seed| {
            let text = super::program(&input(seed, 1024));
            if let Err(first) = crate::compile::lower_source(&text) {
                panic!("{first}\n{text}");
            }
        });
    }

    /// The productions no generated program writes, each with its reason.
    const LEFT_OUT: [(&str, &str); 10] = [
        (
            "Await",
            "takes the handle of a `spawn script`, which needs a second file",
        ),
        (
            "Error",
            "the parser writes it only beside an error it reports",
        ),
        ("Function", "E0215: every function is a method"),
        ("Global", "E0204: not in the language"),
        ("Goto", "E0203: not in the language"),
        (
            "NamespaceDecl",
            "each bare `Throwable` of the other files would need a `use`",
        ),
        ("Require", "needs a second file"),
        ("SpawnScript", "needs a second file"),
        ("StaticLocal", "E0209: not in the language"),
        ("YieldFrom", "E0448: not in the language"),
    ];

    /// The parser alone, over the programs of the test above.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "parses hundreds of whole programs, which Miri takes hours for"
    )]
    fn generated_programs_write_every_construct() {
        let mut written = std::collections::BTreeSet::new();
        for seed in 0..DRAWN {
            let text = super::program(&input(seed, 1024));
            let tree = nvs_syntax::walk::of_source("generated.nvs", &text)
                .unwrap_or_else(|_| panic!("seed {seed} does not parse:\n{text}"));
            written.insert(tree.kind);
            written.extend(tree.descendants().iter().map(|node| node.kind));
        }
        let left_out = |kind: &str| LEFT_OUT.iter().any(|(name, _)| *name == kind);
        let missing: Vec<_> = nvs_syntax::walk::KINDS
            .iter()
            .filter(|kind| !written.contains(*kind) && !left_out(kind))
            .collect();
        assert!(missing.is_empty(), "no seed writes {missing:?}");
        let stale: Vec<_> = LEFT_OUT
            .iter()
            .filter(|(kind, _)| written.contains(kind) || !nvs_syntax::walk::KINDS.contains(kind))
            .collect();
        assert!(
            stale.is_empty(),
            "left out, and written or unknown: {stale:?}"
        );
    }

    /// A program that throws at its start checks little, so most must reach
    /// their end.
    #[test]
    #[cfg_attr(miri, ignore = "compiles and runs machine code, which Miri cannot")]
    fn most_generated_programs_run_to_their_end() {
        let ended = (0..32)
            .filter(|&seed| {
                let text = super::program(&input(seed, 1024));
                super::run(&text, Switches::ON).status == nvs_runtime::OK
            })
            .count();
        assert!(ended >= 20, "{ended} of 32 programs ran to their end");
    }
}
