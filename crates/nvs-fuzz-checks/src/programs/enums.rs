//! The enums of a generated program.
//!
//! `EPlain` counts its cases from 0, `ERank` writes some of its values, and
//! `EHome::Slot` is declared in the class `EHome` and backed by `uint`. The
//! number of their cases, their values and some of their methods are drawn.
//! `EHome` also has the constants, the static properties and the functions that
//! work on arrays keyed by an enum.
//!
//! **No condition compares a variable with a case**, except in
//! [`Enums::narrowed`], whose block ends on the same line. Such a comparison
//! gives the variable the type of that one case, and an `inout` parameter of the
//! enum's type then refuses it. So a drawn condition compares the result of
//! `EHome::of`, or the numbers of two cases.

use std::fmt::Write as _;

use super::{Added, Family, Function, Program, Ty, Var};

static PLAIN: Added = Added {
    name: "EPlain",
    constant: "EPlain::Ab",
    elem: None,
    shown: "(@ as int)",
    grows: false,
};

static RANK: Added = Added {
    name: "ERank",
    constant: "ERank::Ab",
    elem: None,
    shown: "(@ as int)",
    grows: false,
};

static SLOT: Added = Added {
    name: "EHome::Slot",
    constant: "EHome::Slot::Ab",
    elem: None,
    shown: "(@ as uint)",
    grows: false,
};

static MAYBE: Added = Added {
    name: "?EPlain",
    constant: "(1 as ?EPlain)",
    elem: None,
    shown: r"Core\Json::encode(@)",
    grows: false,
};

static PLAINS: Added = Added {
    name: "array<EPlain>",
    constant: "EHome::ofPlains([EPlain::Ab, \"k\" => EPlain::Bc])",
    elem: Some(PLAIN_TY),
    shown: r"Core\Json::encode(@)",
    grows: true,
};

/// An array keyed by an enum, with strings.
static TEXTS: Added = Added {
    name: "array<ERank, string>",
    constant: "EHome::ofTexts([ERank::Bc => \"r\"])",
    elem: None,
    shown: r"Core\Json::encode(@)",
    grows: true,
};

/// An array keyed by an enum, with arrays.
static ROWS: Added = Added {
    name: "array<EPlain, array<int>>",
    constant: "EHome::ofRows([EPlain::Ab => [4]])",
    elem: None,
    shown: r"Core\Json::encode(@)",
    grows: true,
};

const PLAIN_TY: Ty = Ty::Added(&PLAIN);
const RANK_TY: Ty = Ty::Added(&RANK);
const SLOT_TY: Ty = Ty::Added(&SLOT);
const MAYBE_TY: Ty = Ty::Added(&MAYBE);
const PLAINS_TY: Ty = Ty::Added(&PLAINS);
const TEXTS_TY: Ty = Ty::Added(&TEXTS);
const ROWS_TY: Ty = Ty::Added(&ROWS);

/// The three enums. An index into this names one everywhere in the file.
const ENUMS: [Ty; 3] = [PLAIN_TY, RANK_TY, SLOT_TY];

/// The case names of every enum. A program has the first two to four.
const CASES: [&str; 4] = ["Ab", "Bc", "Cd", "De"];

/// The values `ERank` writes on its cases. A case without one counts on from
/// the case before it.
const RANKS: [[&str; 4]; 3] = [
    [" = -2", "", "", " = 10"],
    [" = 10", " = 20", "", " = 5"],
    ["", " = 7", " = -1", ""],
];

/// `EPlain`. Each `@…@` is drawn.
const PLAIN_TEXT: &str = r#"
enum EPlain {
    @cases@
    public const int LIMIT = 3;
    public const string TAG = "tag";
    private const string UNIT = "u";
    public function label(): string { return match ($this) { @labels@ }; }
    public function next(): EPlain { return match ($this) { @nexts@ }; }
    public static function parse(int $n): ?EPlain { return $n as ?EPlain; }
    public static function all(): array<EPlain> { return [@all@]; }
@methods@}
"#;

/// `ERank`.
const RANK_TEXT: &str = r#"
enum ERank@backing@ {
    @cases@
    public function label(): string {
        switch ($this) {
            case ERank::Ab: return Core\Str::repeat("a", 9);
            default: return "rank" . (($this as int) as string);
        }
    }
@methods@}
"#;

/// `EHome` and its enum `Slot`.
const HOME_TEXT: &str = r#"
final class EHome {
    enum Slot: uint {
        Ab = 1, @cases@
        public const Slot FIRST = Slot::Ab;
        public function first(): bool { return $this == Slot::Ab; }
@methods@    }
    public const EPlain FIRST = EPlain::Bc;
    public const array<EPlain> ORDER = [EPlain::Bc, EPlain::Ab];
    public static array<ERank, string> $texts = [ERank::Ab => "e0", ERank::Bc => "e1"];
    public static Slot $slot = Slot::Bc;
    public static function of(EPlain $a): EPlain { return $a; }
    public static function rank(int $n): ERank { return ($n as ?ERank) ?? ERank::Bc; }
    public static function turn(Slot $to): Slot { Slot $was = EHome::$slot; EHome::$slot = $to; return $was; }
    public static function ofPlains(array<EPlain> $a): array<EPlain> { return $a; }
    public static function ofRows(array<EPlain, array<int>> $a): array<EPlain, array<int>> { return $a; }
    public static function ofTexts(array<ERank, string> $a): array<ERank, string> { return $a; }
    public static function with(array<ERank, string> $a, ERank $k, string $v): array<ERank, string> { $a[$k] = $v; return $a; }
    public static function pairTexts(array<ERank, string> $a, string $b): string { return Core\Json::encode($a) . "/" . $b; }
    public static function drainTexts(array<ERank, string> $a): string { $a = []; return "d" . (Lib::fill("d") as string); }
    public static function wipeTexts(inout array<ERank, string> $a): string { $a = []; return "w" . (Lib::fill("w") as string); }
    public static function freeTexts(): string { EHome::$texts = []; return "f" . (Lib::fill("f") as string); }
}
"#;

/// A drawn method of an enum.
struct Method {
    /// Which of [`ENUMS`] has it.
    of: usize,
    is_static: bool,
    function: Function,
}

/// The enums of one program.
#[derive(Default)]
pub(super) struct Enums {
    /// How many cases each of [`ENUMS`] has.
    counts: [usize; 3],
    methods: Vec<Method>,
}

impl Family for Enums {
    fn declare(&mut self, program: &mut Program<'_>) -> String {
        for count in &mut self.counts {
            *count = 2 + program.draw.pick(CASES.len() - 1);
        }
        for added in [&PLAIN, &TEXTS, &RANK, &ROWS, &MAYBE, &SLOT, &PLAINS] {
            program.add_type(added);
        }
        let mut bodies = [const { String::new() }; 3];
        for _ in 0..program.draw.pick(3).min(1) {
            let of = program.draw.pick(ENUMS.len());
            let is_static = program.draw.rarely(3);
            let function = program.signature("m");
            let text = if is_static {
                program.method(&function, "public static", &[])
            } else {
                let this = Var {
                    name: "$this".to_owned(),
                    ty: ENUMS[of],
                    writable: false,
                };
                program.method(&function, "public", &[this])
            };
            bodies[of].push_str(&text);
            self.methods.push(Method {
                of,
                is_static,
                function,
            });
        }
        let [plain, rank, slot] = bodies;
        let mut text = self.plain(program, &plain);
        text.push_str(&self.rank(program, &rank));
        text.push_str(&self.home(program, &slot));
        text
    }

    fn statement(&self, program: &mut Program<'_>, nested: usize) {
        match program.draw.pick(if nested == 0 { 8 } else { 14 }) {
            0 => {
                let value = program.expr(PLAIN_TY, 2);
                program.line(&format!("echo {value}->label(), \"\\n\";"));
            }
            1..=4 => self.element_write(program),
            5 => self.converted(program),
            6 => self.call_statement(program),
            7 => self.narrowed(program),
            8 | 9 => Self::entries(program, nested),
            10 => Self::entries_written(program, nested),
            _ => self.switch(program, nested),
        }
    }

    fn expr(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        // The types of the other families have their own forms.
        let own = [
            PLAIN_TY, RANK_TY, SLOT_TY, MAYBE_TY, PLAINS_TY, TEXTS_TY, ROWS_TY,
        ];
        if matches!(ty, Ty::Added(_)) && !own.contains(&ty) {
            return None;
        }
        let below = depth.saturating_sub(1);
        match program.draw.pick(6) {
            1 => return Some(self.matched(program, ty, below)),
            2 | 3 => {
                if let Some(call) = self.call(program, ty, below) {
                    return Some(call);
                }
            }
            _ => {}
        }
        match ty {
            Ty::Int => Some(Self::int(program, below)),
            Ty::Bool => Some(Self::bool(program, below)),
            Ty::Str => Some(self.str(program, below)),
            Ty::MaybeInt => {
                let value = program.expr(MAYBE_TY, below);
                Some(format!("({value} as ?int)"))
            }
            Ty::MaybeStr => {
                let value = program.expr(MAYBE_TY, below);
                Some(format!("{value}?->label()"))
            }
            Ty::Ints => Some(Self::ints(program, below)),
            Ty::Strs => {
                let texts = program.expr(TEXTS_TY, below);
                Some(format!("Core\\Arr::values({texts})"))
            }
            Ty::Added(_) => Some(self.own(program, ty, below)),
            Ty::Float | Ty::IntOrStr | Ty::Floats | Ty::MaybeStrs | Ty::Rows | Ty::TextRows => None,
        }
    }
}

/// The number of `value`, a case of the enum `of`, as an `int`.
fn number(of: usize, value: &str) -> String {
    if ENUMS[of] == SLOT_TY {
        format!("(({value} as uint) as int)")
    } else {
        format!("({value} as int)")
    }
}

/// The declarations.
impl Enums {
    fn plain(&self, program: &mut Program<'_>, methods: &str) -> String {
        let mut cases = String::new();
        let mut labels = String::new();
        let mut nexts = String::new();
        let mut all = Vec::new();
        for case in &CASES[..self.counts[0]] {
            let _ = write!(cases, "{case}, ");
            let label = program.draw.one(&[
                "Core\\Str::repeat(\"p\", 9)",
                "\"p\"",
                "self::TAG . \"p\"",
                "self::UNIT . self::TAG",
            ]);
            let _ = write!(labels, "EPlain::{case} => {label}, ");
            let next = self.case(program, 0);
            let _ = write!(nexts, "self::{case} => {next}, ");
            all.push(format!("EPlain::{case}"));
        }
        PLAIN_TEXT
            .replace("@cases@", cases.trim_end())
            .replace("@labels@", &labels)
            .replace("@nexts@", &nexts)
            .replace("@all@", &all.join(", "))
            .replace("@methods@", methods)
    }

    fn rank(&self, program: &mut Program<'_>, methods: &str) -> String {
        let values = &RANKS[program.draw.pick(RANKS.len())];
        let mut cases = String::new();
        for (case, value) in CASES.iter().zip(values).take(self.counts[1]) {
            let _ = write!(cases, "{case}{value}, ");
        }
        RANK_TEXT
            .replace("@backing@", program.draw.one(&["", ": int"]))
            .replace("@cases@", cases.trim_end())
            .replace("@methods@", methods)
    }

    fn home(&self, program: &mut Program<'_>, methods: &str) -> String {
        let mut cases = String::new();
        for case in &CASES[1..self.counts[2]] {
            // The last case may have a number that needs more than 32 bits.
            let last = *case == CASES[self.counts[2] - 1];
            let value = if last && program.draw.pick(2) == 1 {
                " = 9000000000"
            } else {
                ""
            };
            let _ = write!(cases, "{case}{value}, ");
        }
        HOME_TEXT
            .replace("@cases@", cases.trim_end())
            .replace("@methods@", methods)
    }
}

/// The expressions.
impl Enums {
    /// One case of the enum `of`.
    fn case(&self, program: &mut Program<'_>, of: usize) -> String {
        let case = CASES[program.draw.pick(self.counts[of])];
        format!("{}::{case}", ENUMS[of].name())
    }

    /// A call of a drawn method that returns `ty`, on a case or on the enum.
    fn call(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        let fitting: Vec<&Method> = self
            .methods
            .iter()
            .filter(|method| method.function.returns == ty)
            .collect();
        if fitting.is_empty() {
            return None;
        }
        let method = fitting[program.draw.pick(fitting.len())];
        Self::call_of(program, method, depth)
    }

    /// A call of `method`, or `None` where an `inout` parameter has no
    /// variable to take.
    fn call_of(program: &mut Program<'_>, method: &Method, depth: usize) -> Option<String> {
        let of = ENUMS[method.of];
        let target = if method.is_static {
            format!("{}::", of.name())
        } else {
            let value = program.expr(of, depth);
            format!("{value}->")
        };
        let args = program.args_of(&method.function, depth)?;
        Some(format!("{target}{}({args})", method.function.name))
    }

    /// A `match` over a case. It names every case, or ends with a `default`.
    fn matched(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> String {
        let of = program.draw.pick(ENUMS.len());
        let subject = program.expr(ENUMS[of], depth);
        let count = self.counts[of];
        let mut arms = String::new();
        let mut shared = false;
        for (at, case) in CASES[..count].iter().enumerate() {
            let last = at + 1 == count;
            if last && !shared && program.draw.rarely(4) {
                arms.push_str("default");
            } else {
                let _ = write!(arms, "{}::{case}", ENUMS[of].name());
            }
            shared = !last && program.draw.rarely(4);
            if shared {
                arms.push_str(", ");
            } else {
                let value = program.expr(ty, depth);
                let _ = write!(arms, " => {value}, ");
            }
        }
        format!("(match ({subject}) {{ {arms}}})")
    }

    fn int(program: &mut Program<'_>, depth: usize) -> String {
        match program.draw.pick(5) {
            0..=2 => {
                let of = program.draw.pick(ENUMS.len());
                let value = program.expr(ENUMS[of], depth);
                number(of, &value)
            }
            3 => "EPlain::LIMIT".to_owned(),
            _ => {
                let texts = program.expr(TEXTS_TY, depth);
                format!("(Core\\Arr::count({texts}) as int)")
            }
        }
    }

    fn bool(program: &mut Program<'_>, depth: usize) -> String {
        match program.draw.pick(4) {
            0 => {
                let left = program.expr(PLAIN_TY, depth);
                let op = program.draw.one(&["==", "!="]);
                let right = program.expr(PLAIN_TY, depth);
                format!("(EHome::of({left}) {op} EHome::of({right}))")
            }
            1 => {
                let of = program.draw.pick(ENUMS.len());
                let left = program.expr(ENUMS[of], depth);
                let right = program.expr(ENUMS[of], depth);
                let op = program.draw.one(&["<", "==", ">="]);
                format!("({} {op} {})", number(of, &left), number(of, &right))
            }
            2 => {
                let value = program.expr(SLOT_TY, depth);
                format!("{value}->first()")
            }
            _ => {
                let value = program.expr(MAYBE_TY, depth);
                format!("(({value} as ?int) == null)")
            }
        }
    }

    fn str(&self, program: &mut Program<'_>, depth: usize) -> String {
        match program.draw.pick(9) {
            0 | 1 => {
                let of = program.draw.pick(2);
                let value = program.expr(ENUMS[of], depth);
                format!("{value}->label()")
            }
            2 => "EPlain::TAG".to_owned(),
            3 => {
                let texts = program.expr(TEXTS_TY, depth);
                let key = program.expr(RANK_TY, depth);
                let other = program.expr(Ty::Str, depth);
                format!("({texts}[{key}] ?? {other})")
            }
            4 => {
                let texts = program.expr(TEXTS_TY, depth);
                format!("Core\\Str::join({texts}, \"+\")")
            }
            _ => self.borrowed(program, depth),
        }
    }

    /// A string made of a part of an array keyed by an enum, and of a later
    /// operand that changes or frees the array.
    fn borrowed(&self, program: &mut Program<'_>, depth: usize) -> String {
        let local = program.target(TEXTS_TY).filter(Var::is_local);
        let (name, later) = match (local, program.closures) {
            (Some(var), _) => {
                let name = var.name;
                let later = match program.draw.pick(4) {
                    0 => format!("EHome::wipeTexts(inout {name})"),
                    1 => format!("EHome::drainTexts({name})"),
                    2 => {
                        let value = program.expr(TEXTS_TY, depth);
                        format!("Core\\Json::encode({name} = {value})")
                    }
                    _ => {
                        let key = self.case(program, 1);
                        let value = program.expr(Ty::Str, depth);
                        format!("({name}[{key}] = {value})")
                    }
                };
                (name, later)
            }
            (None, 0) => ("EHome::$texts".to_owned(), "EHome::freeTexts()".to_owned()),
            (None, _) => (
                "EHome::$texts".to_owned(),
                "EHome::drainTexts(EHome::$texts)".to_owned(),
            ),
        };
        match program.draw.pick(3) {
            0 => format!("EHome::pairTexts({name}, {later})"),
            1 => format!("(Core\\Json::encode({name}) . {later})"),
            _ => {
                let key = program.expr(RANK_TY, 0);
                format!("(({name}[{key}] ?? \"n\") . {later})")
            }
        }
    }

    fn ints(program: &mut Program<'_>, depth: usize) -> String {
        if program.draw.pick(2) == 0 {
            let rows = program.expr(ROWS_TY, depth);
            let key = program.expr(PLAIN_TY, depth);
            let other = program.expr(Ty::Ints, depth);
            format!("({rows}[{key}] ?? {other})")
        } else {
            let (callback, array) =
                program.closure(&[("EPlain", PLAIN_TY)], Ty::Int, PLAINS_TY, depth);
            format!("Core\\Arr::map({array}, {callback})")
        }
    }

    /// An expression of one of the types this file adds.
    fn own(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> String {
        if ty == PLAIN_TY {
            self.plain_value(program, depth)
        } else if ty == RANK_TY {
            if program.draw.pick(2) == 0 {
                return self.case(program, 1);
            }
            let value = program.expr(Ty::Int, depth);
            format!("EHome::rank({value})")
        } else if ty == SLOT_TY {
            match program.draw.pick(4) {
                0 | 1 => self.case(program, 2),
                2 => "EHome::Slot::FIRST".to_owned(),
                _ if program.closures > 0 => "EHome::$slot".to_owned(),
                _ => {
                    let value = program.expr(SLOT_TY, depth);
                    format!("EHome::turn({value})")
                }
            }
        } else if ty == MAYBE_TY {
            let from = [Ty::Int, Ty::Int, Ty::Str][program.draw.pick(3)];
            let value = program.expr(from, depth);
            if from == Ty::Int && program.draw.pick(2) == 1 {
                format!("EPlain::parse({value})")
            } else {
                format!("({value} as ?EPlain)")
            }
        } else if ty == PLAINS_TY {
            self.plains(program, depth)
        } else if ty == TEXTS_TY {
            self.texts(program, depth)
        } else {
            self.rows(program, depth)
        }
    }

    fn plain_value(&self, program: &mut Program<'_>, depth: usize) -> String {
        match program.draw.pick(8) {
            0 | 1 => self.case(program, 0),
            2 => {
                let value = program.expr(PLAIN_TY, depth);
                format!("{value}->next()")
            }
            3 => {
                let value = program.expr(Ty::Int, depth);
                let other = self.case(program, 0);
                format!("(({value} as ?EPlain) ?? {other})")
            }
            4 => {
                let value = program.expr(MAYBE_TY, depth);
                let other = program.expr(PLAIN_TY, depth);
                format!("({value} ?? {other})")
            }
            5 => "EHome::FIRST".to_owned(),
            6 => {
                let list = program.expr(PLAINS_TY, depth);
                let key = program.draw.one(&["0", "\"k\"", "1"]);
                let other = self.case(program, 0);
                format!("({list}[{key}] ?? {other})")
            }
            _ => {
                let value = program.expr(PLAIN_TY, depth);
                format!("EHome::of({value})")
            }
        }
    }

    fn plains(&self, program: &mut Program<'_>, depth: usize) -> String {
        match program.draw.pick(5) {
            0 => {
                let one = self.case(program, 0);
                let two = program.expr(PLAIN_TY, depth);
                format!("EHome::ofPlains([{one}, \"k\" => {two}])")
            }
            1 => "EPlain::all()".to_owned(),
            2 => "EHome::ORDER".to_owned(),
            3 => {
                let rows = program.expr(ROWS_TY, depth);
                format!("Core\\Arr::keys({rows})")
            }
            _ => {
                let list = program.expr(PLAINS_TY, depth);
                format!("Core\\Arr::reverse({list})")
            }
        }
    }

    fn texts(&self, program: &mut Program<'_>, depth: usize) -> String {
        match program.draw.pick(6) {
            0 | 1 => {
                let one = self.case(program, 1);
                let first = program.expr(Ty::Str, depth);
                let two = program.expr(RANK_TY, depth);
                let second = program.expr(Ty::Str, depth);
                format!("EHome::ofTexts([{one} => {first}, {two} => {second}])")
            }
            2 => "EHome::$texts".to_owned(),
            3 => {
                let array = program.expr(TEXTS_TY, depth);
                let key = program.expr(RANK_TY, depth);
                let value = program.expr(Ty::Str, depth);
                format!("EHome::with({array}, {key}, {value})")
            }
            choice => {
                let (member, returns) = if choice == 4 {
                    ("filter", Ty::Bool)
                } else {
                    ("map", Ty::Str)
                };
                let (callback, array) = program.closure(
                    &[("string", Ty::Str), ("ERank", RANK_TY)],
                    returns,
                    TEXTS_TY,
                    depth,
                );
                format!("Core\\Arr::{member}({array}, {callback})")
            }
        }
    }

    fn rows(&self, program: &mut Program<'_>, depth: usize) -> String {
        match program.draw.pick(4) {
            0 | 1 => {
                let one = self.case(program, 0);
                let first = program.expr(Ty::Ints, depth);
                let two = program.expr(PLAIN_TY, depth);
                let second = program.expr(Ty::Ints, depth);
                format!("EHome::ofRows([{one} => {first}, {two} => {second}])")
            }
            2 => {
                let (callback, array) =
                    program.closure(&[("int", Ty::Int)], PLAIN_TY, Ty::Ints, depth);
                format!("Core\\Arr::groupBy({array}, {callback})")
            }
            _ => {
                let (callback, array) = program.closure(
                    &[("array<int>", Ty::Ints), ("EPlain", PLAIN_TY)],
                    Ty::Bool,
                    ROWS_TY,
                    depth,
                );
                format!("Core\\Arr::filter({array}, {callback})")
            }
        }
    }
}

/// The statements.
impl Enums {
    /// A local variable of `ty` that a statement may write. It declares one where
    /// none is in scope, and sometimes beside one that is.
    fn local(program: &mut Program<'_>, ty: Ty) -> String {
        if program.draw.pick(4) != 0
            && let Some(var) = program.var(|var| var.ty == ty && var.writable && var.is_local())
        {
            return var.name;
        }
        program.local(ty, 2);
        program
            .vars
            .last()
            .expect("a variable was declared")
            .name
            .clone()
    }

    /// A write or a removal of one element of an array keyed by an enum.
    fn element_write(&self, program: &mut Program<'_>) {
        let of_rows = program.draw.rarely(3);
        let (ty, elem, key_ty) = if of_rows {
            (ROWS_TY, Ty::Ints, PLAIN_TY)
        } else {
            (TEXTS_TY, Ty::Str, RANK_TY)
        };
        let name = if !of_rows && program.draw.rarely(3) {
            "EHome::$texts".to_owned()
        } else {
            Self::local(program, ty)
        };
        let key = if program.draw.pick(2) == 0 {
            self.case(program, usize::from(!of_rows))
        } else {
            program.expr(key_ty, 1)
        };
        let part = format!("{name}[{key}]");
        let value = program.expr(elem, 2);
        let line = match program.draw.pick(6) {
            0 | 1 => format!("{part} = {value};"),
            2 => format!("unset({part});"),
            // The element is an operand of the value that replaces it.
            3 if of_rows => format!("{part} = Core\\Arr::reverse({part} ?? {value});"),
            3 => format!("{part} = ({part} ?? \"n\") . {value};"),
            4 if of_rows => {
                let item = program.expr(Ty::Int, 1);
                format!("{part} = {value};\n{part}[] = {item};")
            }
            4 => format!("{part} = {value};\n{part} .= \"+\";"),
            _ if of_rows => format!("{name} = EHome::ofRows([{key} => {part} ?? {value}]);"),
            _ => format!("{name} = EHome::with({name}, {key}, {value});"),
        };
        program.line(&line);
        program.cut(&name, ty);
    }

    /// A call of a drawn method, whose result is printed. Where the program has
    /// none, or its `inout` parameter finds no variable, a conversion.
    fn call_statement(&self, program: &mut Program<'_>) {
        let called = self.methods.first().and_then(|method| {
            let call = Self::call_of(program, method, 1)?;
            Some(method.function.returns.shown(&call))
        });
        match called {
            Some(shown) => program.line(&format!("echo {shown}, \"\\n\";")),
            None => self.converted(program),
        }
    }

    /// A conversion of a number or of text into an enum. A failing one throws,
    /// and the `catch` writes a case.
    fn converted(&self, program: &mut Program<'_>) {
        let of = program.draw.pick(ENUMS.len());
        let ty = ENUMS[of];
        let name = Self::local(program, ty);
        let from = if program.draw.rarely(3) {
            Ty::Str
        } else {
            Ty::Int
        };
        let value = program.expr(from, 2);
        let other = self.case(program, of);
        let error = program.fresh("$e");
        program.line(&format!(
            "try {{ {name} = {value} as {}; }} catch (Throwable {error}) {{ echo {error}->message, \"\\n\"; {name} = {other}; }}",
            ty.name()
        ));
    }

    /// A test that narrows a variable, and a read of it as the narrower type.
    fn narrowed(&self, program: &mut Program<'_>) {
        if program.draw.pick(2) == 0 {
            let name = Self::local(program, MAYBE_TY);
            program.line(&format!(
                "if ({name} != null) {{ echo {name}->label(), \"\\n\"; }}"
            ));
            return;
        }
        let of = program.draw.pick(ENUMS.len());
        let name = Self::local(program, ENUMS[of]);
        let case = self.case(program, of);
        let shown = ENUMS[of].shown(&name);
        program.line(&format!(
            "if ({name} == {case}) {{ echo \"is \", {shown}, \"\\n\"; }} else {{ echo \"not \", {shown}, \"\\n\"; }}"
        ));
    }

    /// A loop over the keys and the values of an array keyed by an enum.
    fn entries(program: &mut Program<'_>, nested: usize) {
        let (ty, key_ty, elem) = if program.draw.rarely(3) {
            (ROWS_TY, PLAIN_TY, Ty::Ints)
        } else {
            (TEXTS_TY, RANK_TY, Ty::Str)
        };
        let array = program.expr(ty, 2);
        let scope = program.vars.len();
        let key = program.fresh("$k");
        let value = program.fresh("$v");
        program.line(&format!(
            "foreach ({array} as {} {key} => {} {value}) {{",
            key_ty.name(),
            elem.name()
        ));
        program.declare(&key, key_ty, true);
        program.declare(&value, elem, true);
        program.repeat(nested);
        program.line("}");
        program.vars.truncate(scope);
    }

    /// A loop that writes each value of an array keyed by an enum back.
    fn entries_written(program: &mut Program<'_>, nested: usize) {
        let (ty, elem) = if program.draw.rarely(3) {
            (ROWS_TY, Ty::Ints)
        } else {
            (TEXTS_TY, Ty::Str)
        };
        let name = Self::local(program, ty);
        let scope = program.vars.len();
        let value = program.fresh("$v");
        program.line(&format!(
            "foreach ({name} as inout {} {value}) {{",
            elem.name()
        ));
        program.declare(&value, elem, true);
        program.repeat(nested);
        program.line("}");
        program.vars.truncate(scope);
        program.cut(&name, ty);
    }

    /// A `switch` that names every case and has no `default`. A label without a
    /// `break` runs into the next one.
    fn switch(&self, program: &mut Program<'_>, nested: usize) {
        let of = program.draw.pick(ENUMS.len());
        let subject = program.expr(ENUMS[of], 2);
        program.line(&format!("switch ({subject}) {{"));
        for case in &CASES[..self.counts[of]] {
            program.line(&format!("case {}::{case}:", ENUMS[of].name()));
            program.block(nested - 1);
            if !program.draw.rarely(4) {
                program.line("break;");
            }
        }
        program.line("}");
    }
}
