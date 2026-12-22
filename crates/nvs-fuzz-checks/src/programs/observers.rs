//! Classes whose code runs in the middle of a property access: a
//! `PropertyObserver` that replaces the property being read, a `LateInit` class
//! whose `initProperty` writes other properties, and the `inout` property of an
//! object the callee replaces.
//!
//! In each, a value the compiled code has just read loses its last other
//! reference before it is used
//! (`rule:expressions/an-operand-keeps-its-value-while-later-operands-run`).
//!
//! Each hole in [`DECLARED`] is drawn from [`HOLES`]. The observer may also
//! throw at every ninth call, so a value read before it must be freed.
//!
//! **No handler reads an observed property of its own object**, because that
//! read would run the handler again without an end. **A handler writes values of
//! a fixed length**, because [`Program::cut`] follows statements alone.

use super::{Added, Family, Program, Ty, Var};

/// How deep an expression of a statement goes.
const DEPTH: usize = 2;

static LEAF: Added = Added {
    name: "WLeaf",
    constant: "WLib::leaf(\"l\")",
    elem: None,
    shown: "WLib::shownLeaf(@)",
    grows: true,
};

static SEEN: Added = Added {
    name: "WSeen",
    constant: "(new WSeen(\"c\"))",
    elem: None,
    shown: "WLib::shownSeen(@)",
    grows: true,
};

static LATE: Added = Added {
    name: "WLate",
    constant: "(new WLate())",
    elem: None,
    shown: "WLib::shownLate(@)",
    grows: true,
};

static BOX: Added = Added {
    name: "WBox",
    constant: "(new WBox(\"b\"))",
    elem: None,
    shown: "WLib::shownBox(@)",
    grows: true,
};

/// The declarations. Each `%name%` is a hole [`HOLES`] fills.
const DECLARED: &str = r#"
final class WLeaf {
    public string $text = "lf";
    public int $count = 1;
    public array<string> $rows = ["k" => "r0", "r1"];
}

final class WSeen implements %interfaces% {
    public string $text = "";
    public int $count = 1;
    public array<string> $rows = [];
    public WLeaf $leaf;
    public array<WLeaf> $leaves = [];
    public string $hooked { get => $this->hooked . "h"; set => $value; }

    public function constructor(string $c) {
        $this->text = WLib::text($c);
        $this->rows = WLib::rows($c);
        $this->leaf = WLib::leaf($c);
        $this->leaves = [WLib::leaf($c)];
        $this->hooked = WLib::text($c);
    }

    public function inner(): string { return $this->text; }

    public function innerRow(): string { return $this->rows["k"]; }

    public function onPropertyGet(string $name, mixed $value): void {
        %throws%
        switch ($name) {
            case "text": %text% break;
            case "rows": %rows% break;
            case "leaf": %leaf% break;
            case "leaves": $this->leaves = [WLib::leaf("x")]; break;
            case "hooked": $this->hooked = WLib::text("y"); break;
            default: break;
        }
    }

    public function onPropertySet(string $name, mixed $value): void {
        if ($name == "count") { %counted% }
        %set%
    }

    public function onPropertyChanged(string $name, mixed $value): void { %set% }

    public function beforePropertySet(string $name, mixed $value, array<string> $keys): void { %set% }

    public function beforePropertyUnset(string $name, array<string> $keys): void { %set% }
}

final class WLate implements LateInit {
    public lateinit string $text;
    public lateinit array<string> $rows;
    public lateinit WLeaf $leaf;

    public function initProperty(string $name): void {
        %init%
        switch ($name) {
            case "text": $this->text = WLib::text("i"); break;
            case "rows": $this->rows = WLib::rows("i"); break;
            default: $this->leaf = WLib::leaf("i"); break;
        }
    }
}

final class WBox {
    public string $text;
    public array<string> $rows;
    public WLeaf $leaf;
    public WLate $late;

    public function constructor(string $c) {
        $this->text = WLib::text($c);
        $this->rows = WLib::rows($c);
        $this->leaf = WLib::leaf($c);
        $this->late = new WLate();
    }
}

final class WLib {
    public static string $kept = "kept";
    private static int $turn = 0;

    public static function due(): bool {
        WLib::$turn = WLib::$turn + 1;
        return WLib::$turn % 9 == 0;
    }

    public static function text(string $c): string { return Core\Str::repeat($c, 6); }

    public static function rows(string $c): array<string> { return ["k" => WLib::text($c), WLib::text($c)]; }

    public static function leaf(string $c): WLeaf {
        WLeaf $leaf = new WLeaf();
        $leaf->text = WLib::text($c);
        $leaf->rows = WLib::rows($c);
        return $leaf;
    }

    public static function either(WSeen|WLeaf $u, string $to): string { return $u->text . $to . $u->rows["k"]; }

    public static function swapText(inout string $t, WBox $b): string {
        string $old = $t;
        %swap%
        $t = WLib::text("s");
        return $old . $t;
    }

    public static function swapRows(inout array<string> $r, WBox $b): string {
        %swap%
        $r["k"] = $r["k"] . "s";
        return $r["k"];
    }

    public static function swapLeaf(inout WLeaf $l, inout string $t): string {
        $l = WLib::leaf("n");
        $t = WLib::text("s");
        return $t . $l->text;
    }

    public static function shownLeaf(WLeaf $l): string {
        return $l->text . "," . ($l->count as string) . "," . Core\Json::encode($l->rows);
    }

    public static function shownSeen(WSeen $s): string {
        try {
            return $s->text . "," . ($s->count as string) . "," . Core\Json::encode($s->rows) . ","
                . WLib::shownLeaf($s->leaf) . "," . $s->hooked;
        } catch (RuntimeError) {
            return "threw";
        }
    }

    public static function shownLate(WLate $l): string {
        return $l->text . "," . Core\Json::encode($l->rows) . "," . WLib::shownLeaf($l->leaf);
    }

    public static function shownBox(WBox $b): string {
        return $b->text . "," . Core\Json::encode($b->rows) . "," . WLib::shownLeaf($b->leaf) . ","
            . WLib::shownLate($b->late);
    }
}
"#;

/// What a handler does beside the write of its own property: free a value the
/// caller may be reading.
const ELSEWHERE: &[&str] = &[
    "",
    "WLib::$kept = WLib::text(\"o\");",
    "Store::$text = \"\";",
    "Store::$strs = WLib::rows(\"o\");",
    "Lib::fill(\"o\");",
];

/// The holes of [`DECLARED`], each with the texts it is drawn from.
const HOLES: [(&str, &[&str]); 9] = [
    (
        "%interfaces%",
        &[
            "PropertyObserver",
            "PropertyObserver, PropertyChangeObserver",
            "PropertyObserver, PropertyGuard",
        ],
    ),
    (
        "%throws%",
        &[
            "",
            "Lib::fill(\"g\");",
            "WLib::$kept = WLib::text(\"g\");",
            "if (WLib::due()) { throw new RuntimeError(\"seen\"); }",
        ],
    ),
    (
        "%text%",
        &[
            "$this->text = WLib::text(\"x\");",
            "$this->text = \"\";",
            "WLib::$kept = WLib::text(\"x\");",
        ],
    ),
    (
        "%rows%",
        &[
            "$this->rows = WLib::rows(\"x\");",
            "$this->rows[\"k\"] = WLib::text(\"x\");",
            "unset($this->rows[\"k\"]); $this->rows[\"k\"] = WLib::text(\"z\");",
        ],
    ),
    (
        "%leaf%",
        &[
            "$this->leaf = WLib::leaf(\"x\");",
            "$this->leaf = new WLeaf();",
        ],
    ),
    (
        "%counted%",
        &["", "if (WLib::due()) { throw new RuntimeError(\"set\"); }"],
    ),
    ("%set%", ELSEWHERE),
    (
        "%init%",
        &[
            "WLib::$kept = WLib::text(\"o\");",
            "Store::$text = \"\";",
            "Store::$strs = WLib::rows(\"o\");",
            "if ($name != \"text\" && !isinit($this->text)) { $this->text = WLib::text(\"j\"); }",
            "if ($name != \"leaf\") { $this->leaf = WLib::leaf(\"j\"); }",
        ],
    ),
    (
        "%swap%",
        &[
            "$b->leaf = WLib::leaf(\"w\"); $b->late = new WLate();",
            "$b->leaf = new WLeaf(); $b->late = new WLate(); $b->text = \"\"; $b->rows = WLib::rows(\"w\");",
        ],
    ),
];

/// The classes have no drawn method, so there is nothing to remember.
#[derive(Default)]
pub(super) struct Observers;

impl Family for Observers {
    fn declare(&mut self, program: &mut Program<'_>) -> String {
        for added in [&LEAF, &SEEN, &LATE, &BOX] {
            program.add_type(added);
        }
        let mut text = DECLARED.to_owned();
        for (hole, options) in HOLES {
            text = text.replace(hole, program.draw.one(options));
        }
        text
    }

    fn statement(&self, program: &mut Program<'_>, nested: usize) {
        // A throwing observer would end most programs early without the `try`.
        let caught = program.draw.pick(4) != 0;
        if caught {
            program.line("try {");
        }
        // The variables of the `try` block end with it.
        let scope = program.vars.len();
        match program.draw.pick(if nested == 0 { 7 } else { 9 }) {
            0 | 1 => write_seen(program),
            2 | 3 => write_leaf(program),
            4 => read_back(program),
            5 => swap_leaf(program),
            6 => {
                let text = str(program, DEPTH);
                program.line(&format!("echo {text}, \"\\n\";"));
            }
            _ => each_row(program, nested),
        }
        if caught {
            program.vars.truncate(scope);
            program.catch("RuntimeError");
            program.line("}");
        }
    }

    fn expr(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        let written = match ty {
            Ty::Str => str(program, depth),
            Ty::Int => {
                let seen = program.expr(Ty::Added(&SEEN), depth);
                match program.draw.pick(3) {
                    0 => format!("{seen}->count"),
                    1 => format!("({seen}->count++)"),
                    _ => format!("(Core\\Arr::count({seen}->rows) as int)"),
                }
            }
            Ty::Strs => strs(program, depth),
            _ if ty == Ty::Added(&LEAF) => {
                let owner = owner(program, depth);
                format!("{owner}->leaf")
            }
            _ if ty == Ty::Added(&SEEN) => "(new WSeen(\"e\"))".to_owned(),
            _ if ty == Ty::Added(&LATE) => {
                if program.draw.pick(2) == 0 {
                    "(new WLate())".to_owned()
                } else {
                    let owner = program.expr(Ty::Added(&BOX), depth);
                    format!("{owner}->late")
                }
            }
            _ if ty == Ty::Added(&BOX) => "(new WBox(\"e\"))".to_owned(),
            _ => return None,
        };
        Some(written)
    }
}

/// An object with the properties `text`, `rows` and `leaf`: an observed one, one
/// that initializes late, or a plain one.
fn owner(program: &mut Program<'_>, depth: usize) -> String {
    let ty = [&SEEN, &SEEN, &LATE, &BOX][program.draw.pick(4)];
    program.expr(Ty::Added(ty), depth)
}

/// A read that gives a string through at least one property.
fn read(program: &mut Program<'_>, depth: usize) -> String {
    let owner = owner(program, depth);
    let path = program.draw.one(&[
        "text",
        "rows[\"k\"]",
        "rows[0]",
        "leaf->text",
        "leaf->rows[\"k\"]",
    ]);
    format!("{owner}->{path}")
}

/// A string made of one property read and of a later operand that runs further
/// code.
fn str(program: &mut Program<'_>, depth: usize) -> String {
    match program.draw.pick(12) {
        0 => read(program, depth),
        1..=3 => {
            let one = read(program, depth);
            let two = read(program, depth);
            format!("({one} . {two})")
        }
        4 => {
            let one = read(program, depth);
            let two = program.expr(Ty::Str, depth);
            format!("Lib::pairStr({one}, {two})")
        }
        5 => {
            let late = program.expr(Ty::Added(&LATE), depth);
            let kept = program.draw.one(&[
                "WLib::$kept",
                "Store::$text",
                "(Store::$strs[\"k\"] ?? \"n\")",
            ]);
            let path = program.draw.one(&["text", "rows[\"k\"]", "leaf->text"]);
            format!("({kept} . {late}->{path})")
        }
        6 => {
            let seen = program.expr(Ty::Added(&SEEN), depth);
            let path = program.draw.one(&[
                "inner()",
                "innerRow()",
                "hooked",
                "leaves[0]->text",
                "leaves[0]->rows[\"k\"]",
            ]);
            let later = program.expr(Ty::Str, depth);
            format!("({seen}->{path} . {later})")
        }
        7 => {
            let ty = [&SEEN, &LEAF][program.draw.pick(2)];
            let either = program.expr(Ty::Added(ty), depth);
            let to = read(program, depth);
            format!("WLib::either({either}, {to})")
        }
        8 | 9 => swapped(program, depth),
        10 => {
            let Some(var) = program.var(|var| of(var, &SEEN) && var.name.starts_with('$')) else {
                return read(program, depth);
            };
            format!("\"<{{{0}->text}}-{{{0}->leaf->text}}>\"", var.name)
        }
        _ => {
            let seen = program.expr(Ty::Added(&SEEN), depth);
            let to = program.leaf(Ty::Str);
            let path = program.draw.one(&["text", "leaf->text", "rows[\"k\"]"]);
            format!("({seen}->{path} = {to})")
        }
    }
}

/// Whether the type of `var` is `added`.
fn of(var: &Var, added: &'static Added) -> bool {
    var.ty == Ty::Added(added)
}

/// A call whose `inout` argument is a property of an object the callee replaces.
/// An anonymous function writes no variable, so it has none.
fn swapped(program: &mut Program<'_>, depth: usize) -> String {
    let held = if program.closures > 0 {
        None
    } else {
        program.var(|var| of(var, &BOX) && var.is_local())
    };
    let Some(var) = held else {
        return read(program, depth);
    };
    let name = var.name;
    if program.draw.pick(3) == 0 {
        let path = program.draw.one(&["leaf->rows", "rows"]);
        return format!("WLib::swapRows(inout {name}->{path}, {name})");
    }
    let path = program
        .draw
        .one(&["leaf->text", "text", "late->leaf->text"]);
    format!("WLib::swapText(inout {name}->{path}, {name})")
}

fn strs(program: &mut Program<'_>, depth: usize) -> String {
    let owner = owner(program, depth);
    match program.draw.pick(4) {
        0 | 1 => format!("{owner}->rows"),
        2 => format!("{owner}->leaf->rows"),
        _ => {
            let to = read(program, depth);
            format!("Lib::ofStrs([...{owner}->rows, \"k\" => {to}])")
        }
    }
}

/// A write of a property of an observed object, or of an element of one.
fn write_seen(program: &mut Program<'_>) {
    let Some(var) = program.var(|var| of(var, &SEEN) && var.writable) else {
        return program.local(Ty::Added(&SEEN), DEPTH);
    };
    let name = &var.name;
    let line = match program.draw.pick(10) {
        0 | 1 => {
            let text = program.placed(Ty::Str, DEPTH);
            format!("{name}->text = {text};")
        }
        2 => {
            let text = program.expr(Ty::Str, DEPTH);
            format!("{name}->text .= {text};")
        }
        3 => {
            let text = program.expr(Ty::Str, DEPTH);
            format!("{name}->rows[\"k\"] .= {text};")
        }
        4 => {
            let text = program.placed(Ty::Str, DEPTH);
            format!("{name}->rows[] = {text};")
        }
        5 => {
            let text = program.placed(Ty::Str, DEPTH);
            format!("{name}->leaf->text = {name}->text = {text};")
        }
        6 => {
            let number = program.placed(Ty::Int, DEPTH);
            format!("{name}->count = {number};")
        }
        7 => format!("{name}->leaves[0]->count++;"),
        8 => {
            let text = program.leaf(Ty::Str);
            format!("{name}->hooked = {text};")
        }
        _ => format!("{name}->leaf = {name}->leaves[0];"),
    };
    program.line(&line);
    program.cut(&var.name, var.ty);
}

/// A write through the object a property gives, which nothing else may have.
fn write_leaf(program: &mut Program<'_>) {
    let ty = [&SEEN, &LATE, &BOX][program.draw.pick(3)];
    let Some(var) = program.var(|var| of(var, ty) && var.writable) else {
        return program.local(Ty::Added(ty), DEPTH);
    };
    let name = &var.name;
    let line = match program.draw.pick(6) {
        0 => {
            let text = program.expr(Ty::Str, DEPTH);
            format!("{name}->leaf->text .= {text};")
        }
        1 => {
            let text = program.placed(Ty::Str, DEPTH);
            format!("{name}->leaf->rows[\"k\"] = {text};")
        }
        2 => {
            format!("unset({name}->leaf->rows[\"k\"]);\n{name}->leaf->rows[\"k\"] = {name}->text;")
        }
        3 => format!("{name}->leaf->count += 3;"),
        4 => {
            let leaf = program.expr(Ty::Added(&LEAF), DEPTH);
            format!("{name}->leaf = {leaf};")
        }
        _ => {
            let rows = program.placed(Ty::Strs, DEPTH);
            format!("{name}->rows = [...{rows}, \"k\" => {name}->text];")
        }
    };
    program.line(&line);
    program.cut(&var.name, var.ty);
}

/// A variable that gets a property read and is printed after the object is
/// replaced.
fn read_back(program: &mut Program<'_>) {
    let ty = [&SEEN, &LATE, &BOX][program.draw.pick(3)];
    let Some(var) = program.var(|var| of(var, ty) && var.writable) else {
        return program.local(Ty::Added(ty), DEPTH);
    };
    let (text, rows) = (program.fresh("$l"), program.fresh("$l"));
    let fresh = ty.constant;
    program.line(&format!(
        "string {text} = {0}->text;\narray<string> {rows} = {0}->leaf->rows;\n{0} = {fresh};\n\
         echo {text}, Core\\Json::encode({rows}), \"\\n\";",
        var.name
    ));
    program.declare(&text, Ty::Str, true);
    program.declare(&rows, Ty::Strs, true);
}

/// Two `inout` arguments: a variable, and a property of the object it has.
fn swap_leaf(program: &mut Program<'_>) {
    let Some(var) = program.var(|var| of(var, &LEAF) && var.writable && var.is_local()) else {
        return program.local(Ty::Added(&LEAF), DEPTH);
    };
    program.line(&format!(
        "echo WLib::swapLeaf(inout {0}, inout {0}->text), \"\\n\";",
        var.name
    ));
}

/// A loop over the array of a property, whose rounds may replace that array.
fn each_row(program: &mut Program<'_>, nested: usize) {
    let array = strs(program, DEPTH);
    let value = program.fresh("$w");
    program.line(&format!(
        "foreach ({array} as string {value}) {{\necho {value}, \"\\n\";"
    ));
    let scope = program.vars.len();
    program.declare(&value, Ty::Str, true);
    program.repeat(nested);
    program.vars.truncate(scope);
    program.line("}");
}
