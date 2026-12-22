//! The forms the other files do not write: shapes and anonymous objects, type
//! aliases, attributes and their declarations, destructuring, html templates,
//! durations, `isset`, `empty` and `isinit`, `catch` as an expression, `print`,
//! increments before their operand, text outside the tags, and interpolation of
//! nested parts.
//!
//! The declarations are the class `SForms`, two aliases and two attributes. Each
//! hole in [`DECLARED`] is drawn from [`HOLES`], and up to two methods have a
//! drawn body.
//!
//! **An expression writes a property only from [`Program::leaf`]**, never from a
//! value made of the property itself. [`Program::cut`] follows statements alone,
//! so a write that doubled its own text in a loop would have no bound. A
//! statement that writes more than a leaf ends with a cut.
//!
//! A shape value is shared and not copied, so a write through one variable
//! shows in every value that has the object: an array of points, a nest, or
//! another variable.

use super::{Added, Family, Function, Mode, Program, Ty, Var};

/// How deep an expression of a statement goes.
const DEPTH: usize = 2;

/// The alias `SPoint`, whose third field may be absent.
static POINT: Added = Added {
    name: "SPoint",
    constant: "SForms::point(1, \"p\")",
    elem: None,
    shown: "Core\\Json::encode(@)",
    grows: true,
};

/// The alias `SNest`, which has a point and an array.
static NEST: Added = Added {
    name: "SNest",
    constant: "SForms::nest(\"n\", SForms::point(2, \"c\"), Lib::ofStrs([\"k\" => \"t\"]))",
    elem: None,
    shown: "Core\\Json::encode(@)",
    grows: true,
};

static POINTS: Added = Added {
    name: "array<SPoint>",
    constant: "SForms::pair(SForms::point(3, \"q\"), SForms::noted(4, \"r\"))",
    elem: Some(Ty::Added(&POINT)),
    shown: "Core\\Json::encode(@)",
    grows: true,
};

static MARKUP: Added = Added {
    name: "Core\\Html\\Markup",
    constant: "html`<i>m</i>`",
    elem: None,
    shown: "Core\\Html::toSource(@, \"shown\")",
    grows: true,
};

/// A duration's constant is in parentheses, because `->` may follow it.
static DURATION: Added = Added {
    name: "Core\\Time\\Duration",
    constant: "(5s)",
    elem: None,
    shown: "@->toString()",
    grows: false,
};

/// The declarations. Each `%name%` is a hole [`HOLES`] fills, but for
/// `%methods%`, which the methods with a drawn body replace.
///
/// No folder has the name in `autoload`, and `SForms` is declared here, so
/// nothing is loaded.
const DECLARED: &str = r#"
autoload('./forms', { prefix: 'SForms', code: true });
use Core\Time\Duration;
use Core\Html\Markup;
type SPoint = {x: int, label: string, note?: string};
type SNest = {name: string, at: SPoint, tags: array<string>};
attribute SMark on class, property, method, parameter { code: int, label: string, note?: string }
repeatable attribute STag on class, method { tag: string }

#[SMark(code: SForms::CODE, label: SForms::LABEL)]
%tags%
final class SForms {
    type Turn = {left: string, right: array<string>};

    public const int CODE = %code%;
    public const string LABEL = %label%;
    public const array<string> TAGS = ["k" => "c0", "c1"];
    #[SMark(code: 9, label: "p", note: "n")]
    public lateinit string $late;

    public function constructor() {}

    public static function point(int $x, string $label): SPoint { return {x: $x, label: $label}; }

    public static function noted(int $x, string $note): SPoint {
        return {x: $x, label: "n" . $note, note: $note};
    }

    public static function pair(SPoint $a, SPoint $b): array<SPoint> { return %pair%; }

    public static function nest(string $name, SPoint $at, array<string> $tags): SNest {
        return {name: $name, at: $at, tags: $tags};
    }

    public static function relabel({label: string} $p, string $to): string {
        %relabel%
    }

    public static function turned(inout SPoint $p): string {
        %turned%
    }

    public static function turn(Turn $p): Turn {
        [string $l, string $r] = Lib::ofStrs([Core\Json::encode($p->right), $p->left]);
        return {left: $l, right: [$r]};
    }

    #[SMark(code: 4, label: "m")]
    public static function split(#[SMark(code: 5, label: "q")] SNest $n): array<string> {
        return [...$n->tags, $n->name, "k" => $n->at->label];
    }

    public static function marked(): int {
        var $mark = Core\Attributes::get<SMark>(%marked%);
        var $tags = Core\Attributes::all<STag>(SForms::constructor);
        return ($mark == null ? 0 : $mark->code) + (Core\Arr::count($tags) as int);
    }

    public static function card(string $title, Markup $body): Markup { return %card%; }

    public static function longer(Duration $a, Duration $b): bool { return $a->compareTo($b) > 0; }

    public function kept(string $to): string {
        string $was = isinit($this->late) ? "y" : "-";
        $this->late = $to;
        return $was . $this->late;
    }

%methods%}
"#;

/// The holes of [`DECLARED`], each with the texts it is drawn from.
const HOLES: [(&str, &[&str]); 8] = [
    (
        "%tags%",
        &[
            "#[STag(tag: \"t0\")]",
            "#[STag(tag: \"t0\"), STag(tag: \"t1\")]",
            "#[STag(tag: \"t0\")]\n#[STag(tag: \"t1\")]",
        ],
    ),
    ("%code%", &["3", "0", "-2"]),
    ("%label%", &["\"sl\"", "\"\"", "'<s>'"]),
    ("%pair%", &["[\"k\" => $a, $b]", "[$b, \"k\" => $a]"]),
    (
        "%relabel%",
        &[
            "string $old = $p->label; $p->label = $to; return $old;",
            "return $p->label . ($p->label = $to);",
            "return ($p->label = $to) . $p->label;",
        ],
    ),
    (
        "%turned%",
        &[
            "$p = {x: $p->x ^ 3, label: \"t\" . (Lib::fill(\"t\") as string)}; return $p->label;",
            "SPoint $old = $p; $p = SForms::point(1, \"u\"); return $old->label . $p->label;",
            "$p = {x: 2, label: \"v\", note: $p->label}; return $p->note ?? \"w\";",
        ],
    ),
    (
        "%marked%",
        &[
            "SForms::split",
            "SForms::constructor",
            "SForms::constructor, \"late\"",
            "SForms::split, \"n\"",
        ],
    ),
    (
        "%card%",
        &[
            "html`<p class=\"{$title}\">$title {$body}</p>`",
            "html`{$body}<?= $title . \"&\" ?>` + html`<b><?= $body ?></b>`",
        ],
    ),
];

/// The remaining forms of one program: the methods of `SForms` whose bodies are
/// drawn.
#[derive(Default)]
pub(super) struct Forms {
    methods: Vec<Function>,
}

impl Family for Forms {
    fn declare(&mut self, program: &mut Program<'_>) -> String {
        for added in [&POINT, &NEST, &POINTS, &MARKUP, &DURATION] {
            program.add_type(added);
        }
        let mut text = DECLARED.to_owned();
        for (hole, options) in HOLES {
            text = text.replace(hole, program.draw.one(options));
        }
        let mut methods = String::new();
        for _ in 0..program.draw.pick(3) {
            let mut function = program.signature("s");
            // `Program::expr` calls the functions of `Fns` alone, so a method
            // here has nothing to call itself with.
            function.recursive = false;
            methods.push_str(&program.method(&function, "public static", &[]));
            self.methods.push(function);
        }
        text.replace("%methods%", &methods)
    }

    fn statement(&self, program: &mut Program<'_>, nested: usize) {
        match program.draw.pick(if nested == 0 { 12 } else { 15 }) {
            0 => {
                let text = program.expr(Ty::Str, DEPTH);
                program.line(&format!("print {text};\nprint \"\\n\";"));
            }
            1..=3 => destructure(program),
            4..=6 => write_property(program),
            7 => anonymous_object(program),
            8 => page_text(program),
            9 => caught_element(program),
            10 => remove_if_set(program),
            11 => increment(program),
            12 | 13 => each_point(program, nested),
            _ => when_noted(program, nested),
        }
    }

    fn expr(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        if program.draw.rarely(4)
            && let Some(call) = self.call(program, ty, depth)
        {
            return Some(call);
        }
        let written = match ty {
            Ty::Int => int(program, depth),
            Ty::Bool => bool(program, depth),
            Ty::Str => str(program, depth),
            Ty::Strs => strs(program, depth),
            Ty::MaybeStr => {
                let point = program.expr(Ty::Added(&POINT), depth);
                format!("({point}->note ?? null)")
            }
            _ if ty == Ty::Added(&POINT) => point(program, depth),
            _ if ty == Ty::Added(&NEST) => nest(program, depth),
            _ if ty == Ty::Added(&POINTS) => points(program, depth),
            _ if ty == Ty::Added(&MARKUP) => markup(program, depth),
            _ if ty == Ty::Added(&DURATION) => duration(program, depth),
            _ => return None,
        };
        Some(written)
    }
}

impl Forms {
    /// A call of a method with a drawn body that returns `ty`.
    fn call(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        let fitting: Vec<&Function> = self
            .methods
            .iter()
            .filter(|method| method.returns == ty)
            .collect();
        if fitting.is_empty() {
            return None;
        }
        let method = fitting[program.draw.pick(fitting.len())];
        // An anonymous function writes no variable, and an `inout` argument is
        // one.
        if program.closures > 0 && method.params.iter().any(|of| of.mode == Mode::Inout) {
            return None;
        }
        let args = program.args_of(method, depth)?;
        Some(format!("SForms::{}({args})", method.name))
    }
}

/// A variable in scope whose type is `added`.
fn held(program: &mut Program<'_>, added: &'static Added) -> Option<Var> {
    program.var(|var| var.ty == Ty::Added(added))
}

/// A point to write a property of: a variable, or the point of a nest. The
/// variable is the one to cut after the write.
fn held_point(program: &mut Program<'_>) -> Option<(String, Var)> {
    if program.draw.rarely(3)
        && let Some(nest) = held(program, &NEST)
    {
        return Some((format!("{}->at", nest.name), nest));
    }
    let point = held(program, &POINT)?;
    Some((point.name.clone(), point))
}

fn int(program: &mut Program<'_>, depth: usize) -> String {
    match program.draw.pick(9) {
        0 => "SForms::marked()".to_owned(),
        1 | 2 => {
            let point = program.expr(Ty::Added(&POINT), depth);
            format!("{point}->x")
        }
        3 => {
            let text = program.expr(Ty::Str, depth);
            let other = program.expr(Ty::Int, depth);
            format!("(({text} as int) catch (RuntimeError) => {other})")
        }
        4 => match program.target(Ty::Int) {
            Some(var) => {
                let op = program.draw.one(&["++", "--"]);
                format!("({op}{})", var.name)
            }
            None => "SForms::CODE".to_owned(),
        },
        5 => {
            let text = program.expr(Ty::Str, depth);
            format!("(print {text})")
        }
        6 => {
            let one = program.expr(Ty::Int, depth);
            let two = program.expr(Ty::Str, depth);
            format!("({{x: {one}, label: {two}}}->x)")
        }
        7 => {
            let length = program.expr(Ty::Added(&DURATION), depth);
            format!("({length}->toSeconds() as int)")
        }
        _ => {
            let nest = program.expr(Ty::Added(&NEST), depth);
            format!("(Core\\Arr::count(SForms::split({nest})) as int)")
        }
    }
}

fn bool(program: &mut Program<'_>, depth: usize) -> String {
    match program.draw.pick(6) {
        1 | 2 => {
            let read = if program.draw.pick(2) == 0 {
                held_point(program).map(|(path, _)| format!("{path}->note"))
            } else {
                program
                    .var(|var| Ty::ARRAYS.contains(&var.ty))
                    .map(|var| format!("{0}[\"k\"], {0}[0]", var.name))
            };
            if let Some(read) = read {
                let not = program.draw.one(&["", "!"]);
                return format!("({not}isset({read}))");
            }
        }
        3 => {
            if let Some(var) = program.var(|var| var.ty == Ty::Str || Ty::ARRAYS.contains(&var.ty))
            {
                let key = if var.ty == Ty::Str {
                    ""
                } else {
                    program.draw.one(&["", "[\"k\"]", "[\"m\"]"])
                };
                return format!("empty({}{key})", var.name);
            }
        }
        4 => {
            let one = program.expr(Ty::Added(&DURATION), depth);
            let two = program.expr(Ty::Added(&DURATION), depth);
            return format!("SForms::longer({one}, {two})");
        }
        _ => {}
    }
    let point = program.expr(Ty::Added(&POINT), depth);
    format!("({point} is {{label: string, note: string}})")
}

fn str(program: &mut Program<'_>, depth: usize) -> String {
    match program.draw.pick(14) {
        0 => "SForms::LABEL".to_owned(),
        1 => {
            let point = program.expr(Ty::Added(&POINT), depth);
            format!("{point}->label")
        }
        2..=5 => relabelled(program, depth),
        6 | 7 => interpolated(program, depth),
        8 => {
            let point = program.expr(Ty::Added(&POINT), depth);
            let other = program.expr(Ty::Str, depth);
            format!("({point}->note ?? {other})")
        }
        9 => {
            let markup = program.expr(Ty::Added(&MARKUP), depth);
            format!("Core\\Html::toSource({markup}, \"shown\")")
        }
        10 => {
            let length = program.expr(Ty::Added(&DURATION), depth);
            format!("{length}->toString()")
        }
        11 => {
            let other = program.expr(Ty::Str, depth);
            match program.var(|var| var.ty == Ty::Strs) {
                Some(var) => format!("({}[\"m\"] catch (RuntimeError) => {other})", var.name),
                None => format!("(new SForms())->kept({other})"),
            }
        }
        12 => {
            let one = program.expr(Ty::Str, depth);
            let two = program.expr(Ty::Str, depth);
            format!("({{a: {one}, b: {{c: {two}}}}}->b->c)")
        }
        _ => "(SForms::TAGS[\"k\"] . SForms::class)".to_owned(),
    }
}

/// The label of a point in scope beside a later operand that replaces the label
/// or the whole point.
fn relabelled(program: &mut Program<'_>, depth: usize) -> String {
    let held = if program.closures > 0 {
        None
    } else {
        held_point(program)
    };
    let Some((path, var)) = held else {
        let point = program.expr(Ty::Added(&POINT), depth);
        let to = program.leaf(Ty::Str);
        return format!("SForms::relabel({point}, {to})");
    };
    let to = program.leaf(Ty::Str);
    let after = program.draw.one(&["", "->label"]);
    let later = match program.draw.pick(5) {
        0 => format!("SForms::relabel({path}, {to})"),
        1 => format!("({path}->label = {to})"),
        2 => format!("({path}->label .= \"g\")"),
        3 if var.writable && var.is_local() && var.ty == Ty::Added(&POINT) => {
            format!("SForms::turned(inout {path})")
        }
        _ if var.writable && var.ty == Ty::Added(&POINT) => {
            format!("({path} = SForms::point(6, {to}))->label")
        }
        _ => format!("SForms::relabel({path}, {to})"),
    };
    if after.is_empty() {
        format!("({path}->label . {later})")
    } else {
        format!("({path}->label . {later} . {path}{after})")
    }
}

/// A string or a heredoc with one to three holes, each with a further
/// expression in it.
fn interpolated(program: &mut Program<'_>, depth: usize) -> String {
    let mut parts = String::new();
    for _ in 0..=program.draw.pick(3) {
        let hole = match program.draw.pick(4) {
            1 => held(program, &POINT).map(|var| format!("{}->label", var.name)),
            2 => held(program, &NEST).map(|var| format!("{}->at->label", var.name)),
            _ => program.var(|var| var.ty == Ty::Str).map(|var| var.name),
        };
        // A brace opens a hole only before a `$`, so a static property has none.
        let Some(hole) = hole.filter(|hole| hole.starts_with('$')) else {
            parts.push_str(" t");
            continue;
        };
        if program.draw.pick(2) == 0 {
            parts.push_str(&format!("<{{{hole}}}"));
        } else {
            let more = program.expr(Ty::Str, depth);
            parts.push_str(&format!("[{{{hole} . {more}}}]"));
        }
    }
    if program.draw.rarely(3) {
        format!("<<<TXT\n{parts}\nTXT")
    } else {
        format!("\"{parts}\"")
    }
}

fn strs(program: &mut Program<'_>, depth: usize) -> String {
    match program.draw.pick(5) {
        0 => "SForms::TAGS".to_owned(),
        1 => {
            let nest = program.expr(Ty::Added(&NEST), depth);
            format!("{nest}->tags")
        }
        2 | 3 => {
            let nest = program.expr(Ty::Added(&NEST), depth);
            format!("SForms::split({nest})")
        }
        _ => {
            let left = program.expr(Ty::Str, depth);
            let right = program.expr(Ty::Strs, depth);
            format!("SForms::turn({{left: {left}, right: {right}}})->right")
        }
    }
}

fn point(program: &mut Program<'_>, depth: usize) -> String {
    match program.draw.pick(5) {
        0 => {
            let x = program.expr(Ty::Int, depth);
            let label = program.expr(Ty::Str, depth);
            format!("SForms::point({x}, {label})")
        }
        1 => {
            let x = program.expr(Ty::Int, depth);
            let note = program.expr(Ty::Str, depth);
            format!("SForms::noted({x}, {note})")
        }
        2 => {
            let nest = program.expr(Ty::Added(&NEST), depth);
            format!("{nest}->at")
        }
        3 => {
            let point = program.expr(Ty::Added(&POINT), depth);
            format!("(clone {point})")
        }
        _ => {
            let points = program.expr(Ty::Added(&POINTS), depth);
            let other = program.expr(Ty::Added(&POINT), depth);
            format!("({points}[\"k\"] ?? {other})")
        }
    }
}

fn nest(program: &mut Program<'_>, depth: usize) -> String {
    let name = program.expr(Ty::Str, depth);
    let at = program.expr(Ty::Added(&POINT), depth);
    let tags = program.expr(Ty::Strs, depth);
    format!("SForms::nest({name}, {at}, {tags})")
}

fn points(program: &mut Program<'_>, depth: usize) -> String {
    let one = program.expr(Ty::Added(&POINT), depth);
    let two = program.expr(Ty::Added(&POINT), depth);
    format!("SForms::pair({one}, {two})")
}

fn markup(program: &mut Program<'_>, depth: usize) -> String {
    match program.draw.pick(6) {
        0 => {
            let title = program.expr(Ty::Str, depth);
            let body = program.expr(Ty::Added(&MARKUP), depth);
            format!("SForms::card({title}, {body})")
        }
        1 => {
            let text = program.expr(Ty::Str, depth);
            format!("Core\\Html::escape({text})")
        }
        2 => {
            let one = program.expr(Ty::Added(&MARKUP), depth);
            let two = program.expr(Ty::Added(&MARKUP), depth);
            format!("({one} + {two})")
        }
        _ => {
            let mut parts = String::from("<b>");
            for _ in 0..=program.draw.pick(2) {
                let ty = [Ty::Str, Ty::Added(&MARKUP), Ty::Int][program.draw.pick(3)];
                let var = program.var(|var| var.ty == ty && var.name.starts_with('$'));
                match var {
                    Some(var) if program.draw.pick(2) == 1 => {
                        parts.push_str(&format!("{{{}}}", var.name));
                    }
                    _ => {
                        let value = program.expr(ty, depth);
                        parts.push_str(&format!("<?= {value} ?>"));
                    }
                }
            }
            format!("html`{parts}</b>`")
        }
    }
}

fn duration(program: &mut Program<'_>, depth: usize) -> String {
    if program.draw.pick(3) == 0 {
        let written = program
            .draw
            .one(&["(1h30m)", "(0s)", "(250ms)", "(2d1ns)", "(1m30s)"]);
        return written.to_owned();
    }
    let one = program.expr(Ty::Added(&DURATION), depth);
    match program.draw.pick(4) {
        0 => format!("{one}->negated()"),
        1 => format!("{one}->multipliedBy(2)"),
        choice => {
            let method = if choice == 2 { "plus" } else { "minus" };
            let two = program.expr(Ty::Added(&DURATION), depth);
            format!("{one}->{method}({two})")
        }
    }
}

/// Elements taken out of an array into new variables. Every key a pattern names
/// is in the array, so none of them throws.
fn destructure(program: &mut Program<'_>) {
    let one = program.fresh("$l");
    let two = program.fresh("$l");
    match program.draw.pick(7) {
        0 => {
            let first = program.placed(Ty::Str, DEPTH);
            let second = program.placed(Ty::Str, DEPTH);
            program.line(&format!(
                "[string {one}, string {two}] = Lib::ofStrs([{first}, {second}]);"
            ));
            program.declare(&one, Ty::Str, true);
            program.declare(&two, Ty::Str, true);
        }
        1 => {
            let first = program.placed(Ty::Str, DEPTH);
            let second = program.placed(Ty::Str, DEPTH);
            program.line(&format!(
                "[, string {one}] = Lib::ofStrs([{first}, {second}]);"
            ));
            program.declare(&one, Ty::Str, true);
        }
        2 => {
            let first = program.placed(Ty::Str, DEPTH);
            let second = program.placed(Ty::Strs, DEPTH);
            program.line(&format!(
                "[\"k\" => [string {one}], 0 => array<string> {two}] = \
                 Lib::ofTextRows([\"k\" => [{first}, \"b\"], {second}]);"
            ));
            program.declare(&one, Ty::Str, true);
            program.declare(&two, Ty::Strs, true);
        }
        3 => {
            let first = program.placed(Ty::Int, DEPTH);
            let second = program.placed(Ty::Int, DEPTH);
            program.line(&format!(
                "[float {one}, int {two}] = Lib::ofInts([{first}, {second}]);"
            ));
            program.declare(&one, Ty::Float, true);
            program.declare(&two, Ty::Int, true);
        }
        4 => {
            let pair = points(program, DEPTH);
            program.line(&format!(
                "[\"k\" => SPoint {one}, 0 => {{label: string}} {two}] = {pair};\n\
                 echo {two}->label, \"\\n\";"
            ));
            program.declare(&one, Ty::Added(&POINT), true);
        }
        5 => swap(program, &one, &two),
        _ => rebuild(program, &one, &two),
    }
}

/// Two string variables that take each other's value.
fn swap(program: &mut Program<'_>, one: &str, two: &str) {
    let (Some(left), Some(right)) = (program.target(Ty::Str), program.target(Ty::Str)) else {
        return;
    };
    let (left, right) = (left.name, right.name);
    program.line(&format!(
        "[string {one}, string {two}] = Lib::ofStrs([{left}, {right}]);\n\
         {left} = {two};\n{right} = {one};"
    ));
    program.cut(&left, Ty::Str);
    program.cut(&right, Ty::Str);
}

/// An array taken apart and then made again from its own elements, so the
/// variables have the last references to them.
fn rebuild(program: &mut Program<'_>, one: &str, two: &str) {
    let Some(var) = program.target(Ty::Strs) else {
        return;
    };
    let name = var.name;
    program.line(&format!(
        "if (isset({name}[\"k\"], {name}[0])) {{\n\
         [\"k\" => string {one}, 0 => string {two}] = {name};\n\
         {name} = [{two}, \"k\" => {one} . \"x\"];\n\
         echo {one}, {two}, \"\\n\";\n}}"
    ));
    program.cut(&name, Ty::Strs);
}

/// A write of a property of a point or of a nest.
fn write_property(program: &mut Program<'_>) {
    if program.draw.rarely(3)
        && let Some(var) = held(program, &NEST)
    {
        let name = &var.name;
        let line = match program.draw.pick(4) {
            0 => {
                let at = program.placed(Ty::Added(&POINT), DEPTH);
                format!("{name}->at = {at};")
            }
            1 => {
                let text = program.placed(Ty::Str, DEPTH);
                format!("{name}->name = {text};")
            }
            2 => format!("{name}->tags = [...{name}->tags, {name}->name];"),
            _ => format!("{name}->at = SForms::point({name}->at->x, {name}->at->label . \"w\");"),
        };
        program.line(&line);
        cut_held(program, &var);
        return;
    }
    let Some((path, var)) = held_point(program) else {
        return program.local(Ty::Added(&POINT), DEPTH);
    };
    let line = match program.draw.pick(6) {
        0 | 1 => {
            let text = program.placed(Ty::Str, DEPTH);
            format!("{path}->label = {text};")
        }
        2 => {
            let text = program.expr(Ty::Str, DEPTH);
            format!("{path}->label .= {text};")
        }
        3 => {
            let number = program.placed(Ty::Int, DEPTH);
            format!("{path}->x = {number};")
        }
        // The object has the field only where it was made with it.
        4 => {
            let text = program.placed(Ty::Str, DEPTH);
            format!("if (isset({path}->note)) {{ {path}->note = {text}; }}")
        }
        _ if var.writable => {
            format!("{path} = {{x: {path}->x, label: {path}->label . \"o\", note: {path}->label}};")
        }
        _ => format!("++{path}->x;"),
    };
    program.line(&line);
    cut_held(program, &var);
}

/// [`Program::cut`], for a variable whose object a statement wrote. A variable
/// that nothing may write has its label cut in place.
fn cut_held(program: &mut Program<'_>, var: &Var) {
    if var.writable {
        program.cut(&var.name, var.ty);
        return;
    }
    let shown = var.ty.shown(&var.name);
    let fields: &[&str] = if var.ty == Ty::Added(&NEST) {
        &["name = \"r\"", "tags = []", "at = SForms::point(1, \"r\")"]
    } else {
        &["label = \"r\""]
    };
    let writes: String = fields
        .iter()
        .map(|field| format!(" {}->{field};", var.name))
        .collect();
    program.line(&format!("if (Lib::long({shown})) {{{writes} }}"));
}

/// An anonymous object with a value of the scope in each field. One field is
/// written, and one may move back out.
fn anonymous_object(program: &mut Program<'_>) {
    let name = program.fresh("$o");
    let text = program.placed(Ty::Str, DEPTH);
    let array = program.expr(Ty::Strs, DEPTH);
    let number = program.placed(Ty::Int, DEPTH);
    let point = program.expr(Ty::Added(&POINT), DEPTH);
    let to = program.leaf(Ty::Str);
    program.line(&format!(
        "var {name} = {{a: {text}, b: {array}, inner: {{c: {number}, d: {point}}}}};\n\
         {name}->a = \"n\" . {name}->a;\n\
         {name}->inner->d->label = {to};"
    ));
    if let Some(var) = program.target(Ty::Strs) {
        program.line(&format!(
            "{var} = [];\n{var} = {name}->b;\n\
             {name} = {{a: {name}->a . \"2\", b: {var}, inner: {name}->inner}};",
            var = var.name
        ));
        program.cut(&var.name, Ty::Strs);
    }
    program.line(&format!("echo Core\\Json::encode({name}), \"\\n\";"));
}

/// Text outside the tags, with output tags in it.
fn page_text(program: &mut Program<'_>) {
    let text = program.expr(Ty::Str, DEPTH);
    let markup = program.expr(Ty::Added(&MARKUP), DEPTH);
    program.line(&format!(
        "?>\n<li><?= {text} ?>, {{$text}} <?= {markup} ?></li>\n<?nvs\n;"
    ));
}

/// A read of a key no array literal of the generator has, with a `catch` for
/// each class the read may throw.
fn caught_element(program: &mut Program<'_>) {
    let array = program.expr(Ty::Strs, DEPTH);
    let error = program.fresh("$e");
    let name = program.fresh("$l");
    program.line(&format!(
        "string {name} = {array}[\"m\"] catch (LogicError) => \"l\" \
         catch (RuntimeError {error}) => \"e\" . (Core\\Str::length({error}->message) as string);"
    ));
    program.declare(&name, Ty::Str, true);
}

/// An `unset` of two elements of one array.
fn remove_if_set(program: &mut Program<'_>) {
    let Some(var) = program.var(|var| var.writable && var.ty.elem().is_some()) else {
        return;
    };
    let name = var.name;
    program.line(&format!(
        "if (isset({name}[\"k\"])) {{ unset({name}[\"k\"], {name}[0]); }}"
    ));
}

/// An increment before its operand: a variable, an element or a property.
fn increment(program: &mut Program<'_>) {
    let op = program.draw.one(&["++", "--"]);
    let line = match program.draw.pick(3) {
        0 => program
            .target(Ty::Int)
            .map(|var| format!("{op}{};", var.name)),
        1 => program
            .target(Ty::Ints)
            .map(|var| format!("if (isset({0}[\"k\"])) {{ {op}{0}[\"k\"]; }}", var.name)),
        _ => held_point(program).map(|(path, _)| format!("{op}{path}->x;")),
    };
    program.line(&line.unwrap_or_else(|| ";".to_owned()));
}

/// A loop over points through a narrower shape. Each round writes the point the
/// array has too.
fn each_point(program: &mut Program<'_>, nested: usize) {
    let array = program.expr(Ty::Added(&POINTS), DEPTH);
    let value = program.fresh("$w");
    let to = program.leaf(Ty::Str);
    program.line(&format!(
        "foreach ({array} as {{x: int, label: string}} {value}) {{\n\
         echo {value}->label . ({value}->label = {to}), {value}->x, \"\\n\";"
    ));
    program.repeat(nested);
    program.line("}");
}

/// A block that runs where a point has its optional field, with the field in a
/// variable.
fn when_noted(program: &mut Program<'_>, nested: usize) {
    let Some((path, _)) = held_point(program) else {
        return program.local(Ty::Added(&POINT), DEPTH);
    };
    let name = program.fresh("$l");
    program.line(&format!(
        "if (isset({path}->note)) {{\nstring {name} = {path}->note;"
    ));
    let scope = program.vars.len();
    program.declare(&name, Ty::Str, true);
    program.block(nested - 1);
    program.vars.truncate(scope);
    program.line("}");
}
