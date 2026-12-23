//! Statements that still use a value while program code replaces the place it
//! was read from: a `finally` that writes the returned variable, a key that
//! replaces the array it indexes, a `toString` that replaces the receiver of a
//! `.=`, a hook that replaces its value's source, the class side of `is`, and
//! a callback that replaces the arguments of the `Core` member that calls it,
//! the callback itself included, and a store whose value replaces its target's
//! key or the object that holds its array.
//! A change of a property's array drops a suspended generator, whose `finally`
//! replaces that property or its object ([`dropped`]).
//! And `::class` of a new object at a `class<T>` place, which no variable owns.
//!
//! The code that replaces is `XReg::swap`, drawn from [`HOLES`]. Each form uses
//! the value it read, so a swap never changes what the statement gives
//! (`rule:expressions/an-operand-keeps-its-value-while-later-operands-run`).
//!
//! **Every swap leaves each place usable:** a `"k"` element in each array of
//! strings, and one object in each array of objects. It writes values of a fixed
//! length, because [`Program::cut`] follows variables alone.

use super::{Family, Program, Ty};

/// How deep an expression of a statement goes.
const DEPTH: usize = 2;

/// The declarations. Each `%name%` is a hole [`HOLES`] fills.
const DECLARED: &str = r#"
final class XLeaf {
    public string $text = "";
    public array<string> $rows = [];
    public callable(string, string): string $fn;

    public function constructor(string $c) {
        string $text = XReg::text($c);
        $this->text = $text;
        $this->rows = XReg::rows($c);
        $this->fn = fn (string $v, string $k): string => XReg::swapped($text);
    }

    public static function mine(): string { return "leaf"; }

    public static function named(class<XLeaf> $c): string { return $c::mine(); }
}

final class XHook {
    public string $pad = "";
    public string $a { get { XReg::swap(); return "a"; } }
    public string $b = "b";
    public string $kept { get => "n"; set(string $value) { XReg::swap(); } }

    public function constructor() { $this->pad = XReg::text("p"); }
}

final class XTag implements Stringable {
    public function toString(): string { XReg::swap(); return "t"; }
}

final class XKeep {
    public array<?Iterator<int>> $loud = [];
    public string $name = "first";
}

final class XOwner {
    public XKeep $keep;

    public function constructor() { $this->keep = new XKeep(); }

    public function numbers(int $how): Iterator<int> {
        try { yield 1; yield 2; } finally {
            if ($how == 0) {
                $this->keep->loud = ["x" => null, "y" => null, "z" => null];
            } elseif ($how == 1) {
                XKeep $new = new XKeep();
                $new->name = "second";
                $this->keep = $new;
            }
            echo "finally ", Core\Arr::count($this->keep->loud), "\n";
        }
    }

    public function fill(int $how): void {
        Iterator<int> $g = $this->numbers($how);
        $g->advance();
        array<?Iterator<int>> $rows = ["b" => null];
        $rows["a"] = $g;
        $this->keep->loud = $rows;
    }

    public static function change(array<?Iterator<int>> $rows): array<?Iterator<int>> {
        $rows["a"] = null;
        $rows["c"] = null;
        return $rows;
    }

    public static function cut(array<?Iterator<int>> $rows): array<?Iterator<int>> {
        unset($rows["a"]);
        $rows["c"] = null;
        return $rows;
    }

    public function shown(): string {
        string $all = $this->keep->name;
        foreach ($this->keep->loud as string $k => ?Iterator<int> $v) { $all .= $k . ($v == null ? "-" : "+"); }
        return $all;
    }
}

final class XReg {
    public static string $text = "xt";
    public static array<string> $rows = ["k" => "x0", "x1"];
    public static ?XLeaf $leaf = null;
    public static array<XLeaf> $leaves = [];
    public static array<mixed> $mixed = [];
    private static int $turn = 0;

    public static function text(string $c): string { return Core\Str::repeat($c, 24); }

    public static function rows(string $c): array<string> { return ["k" => XReg::text($c), XReg::text($c)]; }

    public static function fill(): void {
        XReg::$text = XReg::text("f");
        XReg::$rows = XReg::rows("f");
        XReg::$leaf = new XLeaf("f");
        XReg::$leaves = [new XLeaf("f")];
        XReg::$mixed = [new XHook()];
    }

    public static function swap(): void {
        XReg::$turn = XReg::$turn + 1;
        %throws%
        %first%
        %second%
        Lib::fill("x");
    }

    public static function key(): string { XReg::swap(); return "k"; }

    public static function swapped(string $s): string { XReg::swap(); return $s; }

    public function leafClass(): class<XLeaf> { XReg::swap(); return XLeaf::class; }

    public static function isLeaf(): bool {
        XReg $r = new XReg();
        return XReg::$leaf is $r->leafClass();
    }

    public static function late(string $s): string {
        try { return $s; } finally { $s = XReg::text("n"); %finally% }
    }

    public static function lateRows(array<string> $r): array<string> {
        try { return $r; } finally { %rows% XReg::swap(); }
    }

    public static function lateLeaf(): string {
        XLeaf $l = new XLeaf("l");
        try { return $l->text; } finally { $l = new XLeaf("m"); %finally% }
    }

    public static function shown(): string {
        return XReg::$text . Core\Json::encode(XReg::$rows) . XReg::$leaves[0]->text . (XReg::$leaf?->text ?? "-");
    }
}
"#;

/// What `XReg::swap` replaces. The first also frees the most.
const SWAPS: &[&str] = &[
    "XReg::fill();",
    "XReg::$text = \"\";",
    "XReg::$rows = XReg::rows(\"s\");",
    "XReg::$rows[\"k\"] = XReg::text(\"e\");",
    "XReg::$leaf = null;",
    "XReg::$leaves = [new XLeaf(\"s\")];",
    "XReg::$leaves[0]->text = \"\"; XReg::$leaves[0]->rows = XReg::rows(\"i\");",
    "XReg::$mixed = [new XHook()];",
];

/// The holes of [`DECLARED`], each with the texts it is drawn from.
const HOLES: [(&str, &[&str]); 5] = [
    (
        "%throws%",
        &[
            "",
            "if (XReg::$turn % 7 == 0) { throw new RuntimeError(\"swap\"); }",
        ],
    ),
    ("%first%", SWAPS),
    ("%second%", SWAPS),
    (
        "%finally%",
        &[
            "Lib::fill(\"n\");",
            "XReg::swap();",
            "try { XReg::swap(); } catch (RuntimeError) { Lib::fill(\"n\"); }",
        ],
    ),
    (
        "%rows%",
        &["$r = [];", "$r[\"k\"] = \"n\";", "unset($r[\"k\"]);"],
    ),
];

/// The classes have no drawn method, so there is nothing to remember.
#[derive(Default)]
pub(super) struct Replacers;

impl Family for Replacers {
    fn declare(&mut self, program: &mut Program<'_>) -> String {
        let mut text = DECLARED.to_owned();
        for (hole, options) in HOLES {
            text = text.replace(hole, program.draw.one(options));
        }
        text
    }

    fn statement(&self, program: &mut Program<'_>, _nested: usize) {
        // A throwing swap would end most programs early without the `try`.
        let caught = program.draw.pick(4) != 0;
        if caught {
            program.line("try {");
        }
        // The variables of the `try` block end with it.
        let scope = program.vars.len();
        // Every place has a value of its own when the form reads it.
        program.line("XReg::fill();");
        match program.draw.pick(9) {
            0 => destructure(program),
            7 | 8 => store(program),
            1 | 2 => append(program),
            3 => hooked_write(program),
            4 if program.draw.pick(3) != 0 => dropped(program),
            4 => {
                let name = program.fresh("$x");
                program.line(&format!(
                    "class<XLeaf> {name} = (new XLeaf(\"c\"))::class;\n\
                     echo {name}::mine(), \"\\n\";"
                ));
            }
            _ => {
                let text = str(program, DEPTH);
                program.line(&format!("echo {text}, \"\\n\";"));
            }
        }
        program.line("echo XReg::shown(), \"\\n\";");
        if caught {
            program.vars.truncate(scope);
            program.catch("RuntimeError");
            program.line("}");
        }
    }

    fn expr(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        let written = match ty {
            Ty::Str => str(program, depth),
            Ty::Bool => program
                .draw
                .one(&[
                    "XReg::isLeaf()",
                    "((XReg::$mixed[0] ?? null) is tainted { a: string, b: string })",
                    "(new XHook() is tainted { a: string, b: string })",
                ])
                .to_owned(),
            Ty::Strs => {
                let rows = program.expr(Ty::Strs, depth);
                format!("XReg::lateRows({rows})")
            }
            _ => return None,
        };
        Some(written)
    }
}

/// A string read from a place its own expression replaces.
fn str(program: &mut Program<'_>, depth: usize) -> String {
    match program.draw.pick(9) {
        0 => "XReg::lateLeaf()".to_owned(),
        7 | 8 => called_back(program),
        1 | 2 => {
            let text = program.expr(Ty::Str, depth);
            format!("XReg::late({text})")
        }
        3 => "(XReg::$rows[XReg::key()] ?? \"none\")".to_owned(),
        4 => {
            let read = program
                .draw
                .one(&["XReg::$text", "(XReg::$rows[\"k\"] ?? \"none\")"]);
            format!("({read} . new XTag())")
        }
        5 => {
            let text = program.expr(Ty::Str, depth);
            format!("({text} . XReg::$rows[XReg::key()])")
        }
        _ => "XLeaf::named((new XLeaf(\"d\"))::class)".to_owned(),
    }
}

/// A `Core` member whose callback replaces the arguments the member still reads:
/// the array, the text, and the callback it calls again.
fn called_back(program: &mut Program<'_>) -> String {
    let callback = program.draw.one(&[
        "XReg::$leaves[0]->fn",
        "fn (string $v, string $k): string => XReg::swapped($v)",
    ]);
    let rows = program.draw.one(&[
        "[\"a\", \"b\", \"c\"]",
        "XReg::$rows",
        "XReg::$leaves[0]->rows",
    ]);
    match program.draw.pick(4) {
        0 | 1 => format!("Core\\Str::join(Core\\Arr::map({rows}, {callback}))"),
        2 => format!("Core\\Json::encode(Core\\Arr::mapKeys({rows}, {callback}))"),
        _ => "Core\\Regex::replaceWith(XReg::$text, \"^.\", \
              fn (Core\\Regex\\Match $m): string => XReg::swapped(\"m\"))"
            .to_owned(),
    }
}

/// A store into an element whose value, or whose key, replaces what the target's
/// key and object were read from.
fn store(program: &mut Program<'_>) {
    let key = program.draw.one(&[
        "XReg::$text",
        "(XReg::$text)",
        "XReg::$rows[\"k\"]",
        "(XReg::$rows[\"k\"])",
        "XReg::key()",
    ]);
    let op = program.draw.one(&["??=", "??.=", "="]);
    let text = program.expr(Ty::Str, DEPTH);
    let value = format!("XReg::swapped({text})");
    if program.draw.pick(2) == 0 {
        let name = program.fresh("$x");
        program.line(&format!(
            "array<string> {name} = [\"k\" => \"v\"];\n\
             {name}[{key}] {op} {value};\n\
             echo Core\\Json::encode({name}), \"\\n\";"
        ));
        return;
    }
    let held = program.fresh("$x");
    program.line(&format!(
        "XLeaf {held} = XReg::$leaves[0];\n\
         XReg::$leaves[0]->rows[{key}] {op} {value};\n\
         echo Core\\Json::encode({held}->rows), \"\\n\";"
    ));
}

/// A change of a property's array that drops a suspended generator, whose
/// `finally` replaces the property, replaces its object or only reads it: an
/// element write, an `unset`, or a function that gets the array and returns it.
fn dropped(program: &mut Program<'_>) {
    let owner = program.fresh("$x");
    let how = program.draw.pick(3);
    let place = format!("{owner}->keep->loud");
    let change = match program.draw.pick(4) {
        0 => format!("{place}[\"a\"] = null;"),
        1 => format!("unset({place}[\"a\"]);"),
        2 => format!("{place} = XOwner::change({place});"),
        _ => format!("{place} = XOwner::cut({place});"),
    };
    program.line(&format!(
        "XOwner {owner} = new XOwner();\n{owner}->fill({how});\n{change}\n\
         echo {owner}->shown(), \"\\n\";"
    ));
}

/// A destructuring whose key replaces the array it takes apart.
fn destructure(program: &mut Program<'_>) {
    let (one, two) = (program.fresh("$x"), program.fresh("$x"));
    let from = program.draw.one(&["XReg::$rows", "XReg::$leaves[0]->rows"]);
    program.line(&format!(
        "[XReg::key() => string {one}, 0 => string {two}] = {from};\necho {one}, {two}, \"\\n\";"
    ));
    program.declare(&one, Ty::Str, true);
    program.declare(&two, Ty::Str, true);
}

/// A `.=` whose right side replaces the target's receiver, array or key.
fn append(program: &mut Program<'_>) {
    let target = program.draw.one(&[
        "XReg::$leaves[0]->text",
        "XReg::$leaves[0]->rows[\"k\"]",
        "XReg::$rows[\"k\"]",
        "XReg::$rows[XReg::key()]",
        "XReg::$text",
    ]);
    let value = match program.draw.pick(3) {
        0 | 1 => "new XTag()".to_owned(),
        _ => str(program, DEPTH),
    };
    program.line(&format!("{target} .= {value};"));
}

/// An assignment used as a value, whose `set` hook replaces what was assigned.
fn hooked_write(program: &mut Program<'_>) {
    let (hook, given) = (program.fresh("$x"), program.fresh("$x"));
    let read = program.draw.one(&[
        "XReg::$text",
        "XReg::$rows[\"k\"]",
        "XReg::$leaves[0]->text",
    ]);
    let ty = program.draw.one(&["mixed", "XHook"]);
    program.line(&format!(
        "{ty} {hook} = new XHook();\nmixed {given} = {hook}->kept = {read};\n\
         echo Core\\Json::encode({given}), \"\\n\";"
    ));
}
