//! The classes of a generated program: an interface with a default method, an
//! abstract class, two classes below it, a class with property hooks, and an
//! `extend` block for `Core\ObjectMap`.
//!
//! `CShape` is the interface, `CBase` implements it, `CMid` extends `CBase`,
//! and `CLow` extends `CMid`. `CHook` has the hooks and holds a `CBase`. `CLib`
//! has the static functions that give a value its declared type or free it.
//! A program has at most one of `CLow`, `CHook` and the block, because each
//! program is compiled twice and a long one costs time.
//!
//! **No class has a destructor.** The language has none and refuses the name
//! (`rule:classes/no-destructors`), so a program cannot see when an object is
//! freed. `CLib::dropped` frees the last reference to an object inside a method
//! of that object instead, and the method then reads `$this`.
//!
//! **No class is generic**, because a program cannot declare one
//! (`rule:types/no-user-generics`). The block extends the generic `ObjectMap`.
//!
//! **`cShown` ends for every object.** Objects can form a cycle through `cNext`,
//! so `cShown` prints one property of the next object and never calls the
//! `cShown` of it. It calls no drawn code but the `get` hooks, and those cannot
//! throw.
//!
//! **An unwritten `lateinit` property is read only behind `isinit`**, so it is
//! never among the properties a drawn body has in scope. A hooked array is there
//! to read alone, because an element of one cannot be written.

use super::{Added, Family, Function, Mode, Param, Program, Ty, Var};

static SHAPE: Added = Added {
    name: "CShape",
    constant: "CLib::shape(CMid::cOf())",
    elem: None,
    shown: "@->cShown()",
    grows: true,
};

static BASE: Added = Added {
    name: "CBase",
    constant: "CLib::base(CMid::cOf())",
    elem: None,
    shown: "@->cShown()",
    grows: true,
};

static MID: Added = Added {
    name: "CMid",
    constant: "CMid::cOf()",
    elem: None,
    shown: "@->cShown()",
    grows: true,
};

static LOW: Added = Added {
    name: "CLow",
    constant: "CLow::cLow()",
    elem: None,
    shown: "@->cShown()",
    grows: true,
};

static HOOK: Added = Added {
    name: "CHook",
    constant: "CHook::cOf()",
    elem: None,
    shown: "@->cShown()",
    grows: true,
};

/// The types a drawn property has. A test for `null` narrows no property that
/// can be written, so none of them is nullable.
const PROPS: [Ty; 6] = [Ty::Str, Ty::Strs, Ty::TextRows, Ty::Ints, Ty::Int, Ty::Rows];

/// The types a static property has: those `Lib` has a `free…` function for,
/// which the drawn expressions call for every static property.
const STATIC_PROPS: [Ty; 4] = [Ty::Strs, Ty::Str, Ty::TextRows, Ty::Ints];

/// A property of a generated class.
#[derive(Clone, Debug)]
struct Prop {
    /// Without its `$`.
    name: String,
    ty: Ty,
    /// Whether a body may write it and its elements.
    writable: bool,
}

impl Prop {
    /// The property of the object `of`, as a variable in scope.
    fn on(&self, of: &str, writable: bool) -> Var {
        Var {
            name: format!("{of}->{}", self.name),
            ty: self.ty,
            writable: writable && self.writable,
        }
    }
}

/// Where a drawn method is declared, which says what it can be called on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Shape,
    Base,
    /// A static method of `CBase`.
    Static,
    Hook,
}

/// The classes of one program.
#[derive(Default)]
pub(super) struct Classes {
    /// The parameters of `CBase::constructor`, which `CMid` inherits and `CLow`
    /// repeats: the `readonly` property, and the first value of `props[0]`.
    constructor: Vec<Param>,
    /// The properties of `CBase`, the `readonly` one last.
    props: Vec<Prop>,
    /// The `lateinit` property of `CMid`.
    late: Option<Prop>,
    /// The hooked properties of `CHook`: a string, an array and a number.
    hooks: Vec<Prop>,
    /// The static properties of `CBase`, without the class.
    statics: Vec<(String, Ty)>,
    methods: Vec<(Owner, Function)>,
    /// Each class constant as a program reads it.
    constants: Vec<(String, Ty)>,
    /// The constant `CShape` and each class below it have a value for.
    path: String,
    /// The default method of `CShape`. It takes and returns a string.
    greet: String,
    /// Whether the program has `CLow`.
    low: bool,
    /// Whether the program has the `extend` block, and `CLib::tally` with it.
    tools: bool,
}

/// The signature in `method`, a text [`Program::method`] wrote, from the word
/// `function` to the result type.
fn header(method: &str) -> &str {
    let from = method
        .find("function ")
        .expect("a method's text has the word");
    let to = method.find(" {\n").expect("a method's text has a body");
    &method[from..to]
}

/// The value a property of `ty` starts with. An array has the keys `"k"` and
/// `0`, which the drawn expressions read most, so few of those reads throw.
const fn initial(ty: Ty) -> &'static str {
    match ty {
        Ty::Strs => r#"["k" => "r", "s"]"#,
        Ty::Ints => r#"["k" => 4, 5]"#,
        Ty::TextRows => r#"["k" => ["k" => "r", "s"], ["k" => "t", "u"]]"#,
        Ty::Rows => r#"["k" => ["k" => 4, 5], ["k" => 6, 7]]"#,
        _ => ty.constant(),
    }
}

/// The parameters of `function` as the arguments of a call that passes each on.
fn forwarded(function: &Function) -> String {
    let args: Vec<_> = function
        .params
        .iter()
        .map(|param| match param.mode {
            Mode::Plain | Mode::Default => format!("${}", param.name),
            Mode::Inout => format!("inout ${}", param.name),
            Mode::Variadic => format!("...${}", param.name),
        })
        .collect();
    args.join(", ")
}

/// A parameter that takes its argument by value.
fn plain(name: String, ty: Ty) -> Param {
    Param {
        name,
        ty,
        mode: Mode::Plain,
    }
}

/// A constructor with `params`, for [`Program::args_of`].
fn constructor(params: &[Param]) -> Function {
    Function {
        name: "constructor".to_owned(),
        params: params.to_vec(),
        returns: Ty::Int,
        recursive: false,
    }
}

impl Family for Classes {
    fn declare(&mut self, program: &mut Program<'_>) -> String {
        let extra = program.draw.pick(4);
        self.low = extra == 1;
        let hooked = extra == 2;
        self.tools = extra == 3;
        self.members(program);
        let mut text = self.base(program);
        if self.low {
            text.push_str(&self.lowest(program));
        }
        if hooked {
            text.push_str(&self.hooked(program));
        }
        if self.tools {
            text.push_str(&tools(program));
        }
        text.push_str(&self.library(program.kin.is_some()));
        if let Some(data) = program.kin {
            program.kin_text = program.aside(data, |program| self.kin(program));
        }
        for (class, has) in [
            (&MID, true),
            (&BASE, true),
            (&SHAPE, true),
            (&LOW, self.low),
            (&HOOK, hooked),
        ] {
            if has {
                program.add_type(class);
            }
        }
        text
    }

    fn statement(&self, program: &mut Program<'_>, nested: usize) {
        let written = match program.draw.pick(9) {
            1 | 2 => self.on_properties(program, nested),
            3 => self.hook_write(program),
            4 => self.late_write(program),
            5 => self.link(program),
            6 => self.narrowed(program, nested),
            7 => self.half_built(program),
            8 => self.chain(program),
            _ => None,
        };
        if written.is_none() {
            let class = self.class(program);
            program.local(Ty::Added(class), 2);
        }
    }

    fn expr(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        if let Ty::Added(class) = ty
            && self.classes().contains(&class)
        {
            return Some(self.object(program, class, depth));
        }
        let drawn = match program.draw.pick(6) {
            1 | 2 => self.call(program, ty, depth),
            3 => self.on_part(program, ty, depth),
            4 => self.late_read(program, ty, depth),
            5 => self.constant(program, ty),
            _ => None,
        };
        drawn.or_else(|| match ty {
            Ty::Str => Some(self.str(program, depth)),
            Ty::Int => Some(self.int(program, depth)),
            Ty::Bool => Some(self.bool(program, depth)),
            _ => self.call(program, ty, depth),
        })
    }
}

/// The declarations.
impl Classes {
    /// Draws the names and the types of the members of `CBase` and `CMid`.
    fn members(&mut self, program: &mut Program<'_>) {
        for _ in 0..2 + program.draw.pick(2) {
            let ty = PROPS[program.draw.pick(PROPS.len())];
            self.props.push(Prop {
                name: program.fresh("p"),
                ty,
                writable: true,
            });
        }
        let kept = [Ty::MaybeStr, Ty::Strs, Ty::MaybeInt, Ty::Str][program.draw.pick(4)];
        let readonly = program.fresh("r");
        self.constructor = vec![
            plain(readonly.clone(), kept),
            plain(program.fresh("p"), self.props[0].ty),
        ];
        self.props.push(Prop {
            name: readonly,
            ty: kept,
            writable: false,
        });
        let late = PROPS[program.draw.pick(PROPS.len())];
        self.late = Some(Prop {
            name: program.fresh("late"),
            ty: late,
            writable: true,
        });
        for _ in 0..2 {
            let ty = STATIC_PROPS[program.draw.pick(STATIC_PROPS.len())];
            self.statics.push((program.fresh("s"), ty));
        }
        self.greet = program.fresh("greet");
    }

    /// The properties of `$this` in a method of `CBase` or `CMid`, and the
    /// static properties through `self`.
    fn own(&self) -> Vec<Var> {
        let mut own: Vec<_> = self
            .props
            .iter()
            .map(|prop| prop.on("$this", true))
            .collect();
        own.extend(self.static_vars("self"));
        own
    }

    /// The static properties of `CBase`, read through `class`.
    fn static_vars(&self, class: &str) -> Vec<Var> {
        self.statics
            .iter()
            .map(|(name, ty)| Var {
                name: format!("{class}::${name}"),
                ty: *ty,
                writable: true,
            })
            .collect()
    }

    /// Draws a method of `owner`, and gives its text.
    fn drawn(
        &mut self,
        program: &mut Program<'_>,
        owner: Owner,
        modifiers: &str,
        own: &[Var],
    ) -> (Function, String) {
        let mut function = program.signature("m");
        // No body of this family calls a method of it, so none counts a depth.
        function.recursive = false;
        let text = program.method(&function, modifiers, own);
        self.methods.push((owner, function.clone()));
        (function, text)
    }

    /// `CShape`, `CBase` and `CMid`, which has the one method both leave abstract.
    fn base(&mut self, program: &mut Program<'_>) -> String {
        let own = self.own();
        let (_, made) = self.drawn(program, Owner::Shape, "public", &own);
        let (_, shared) = self.drawn(program, Owner::Base, "public", &own);
        let statics = self.static_vars("self");
        let (_, fixed) = self.drawn(program, Owner::Static, "public static", &statics);
        let shape = header(&made);
        let greet = &self.greet;
        let path = program.fresh("K");
        self.path.clone_from(&path);
        self.constants.push((format!("CShape::{path}"), Ty::Str));
        self.constants.push((format!("CMid::{path}"), Ty::Str));
        let mut text = format!(
            r#"
interface CShape {{
    public const string {path} = "shape";
    public {shape};
    public function cShown(): string;
    public function {greet}(string $a): string {{
        return self::{path} . static::{path} . $this->cShown() . $a;
    }}
}}

abstract class CBase implements CShape, Stringable {{
"#
        );
        for (name, ty) in &self.statics {
            text.push_str(&format!(
                "public static {} ${name} = {};\n",
                ty.name(),
                initial(*ty)
            ));
        }
        let first = &self.props[0];
        let (kept, start) = (&self.constructor[0], &self.constructor[1]);
        text.push_str(&format!("public {} ${};\n", first.ty.name(), first.name));
        for prop in self.props[1..].iter().filter(|prop| prop.writable) {
            text.push_str(&format!(
                "public {} ${} = {};\n",
                prop.ty.name(),
                prop.name,
                initial(prop.ty)
            ));
        }
        let shown: Vec<_> = self
            .props
            .iter()
            .map(|prop| format!("Core\\Json::encode($this->{})", prop.name))
            .collect();
        text.push_str(&format!(
            r#"public ?CBase $cNext = null;
public function constructor(public readonly {kept_ty} ${kept}, {ty} ${start}) {{ $this->{first} = ${start}; }}
abstract public {shape};
{shared}{fixed}public static function cMake({kept_ty} $r, {ty} $a): static {{ return new static($r, $a); }}
public function cWith({ty} $a): static {{
    var $copy = clone $this;
    $copy->{first} = $a;
    if ($copy is static) {{ return $copy; }}
    return $this;
}}
public function cLink(CBase $next): static {{
    $this->cNext = $next;
    return $this;
}}
public function cDrop(string $a): string {{
    CLib::$held = null;
    return $a . (Lib::fill("h") as string) . $this->cShown();
}}
public function toString(): string {{ return (static::class as string) . $this->cShown(); }}
public function cShown(): string {{
    return {shown} . Core\Json::encode($this->cNext?->{first});
}}
}}
"#,
            kept_ty = kept.ty.name(),
            kept = kept.name,
            ty = first.ty.name(),
            start = start.name,
            first = first.name,
            shown = shown.join(" . "),
        ));
        text.push_str(&self.middle(&path, &made));
        text
    }

    /// `CMid`, with `made`, the method `CBase` leaves abstract, and a value of its
    /// own for the constant `path`.
    fn middle(&self, path: &str, made: &str) -> String {
        let late = self.late.as_ref().expect("`members` drew it");
        let (kept, start) = (&self.constructor[0], &self.constructor[1]);
        format!(
            r#"
class CMid extends CBase {{
public const string {path} = "mid";
public lateinit {late_ty} ${late};
public static function cOf(): CMid {{ return new CMid({kept}, {start}); }}
{made}public function cShown(): string {{
    return parent::cShown() . (isinit($this->{late}) ? Core\Json::encode($this->{late}) : "-");
}}
}}
"#,
            late_ty = late.ty.name(),
            late = late.name,
            kept = initial(kept.ty),
            start = initial(start.ty),
        )
    }

    /// `CLow`: a constructor that calls its parent's, an override that passes
    /// its parameters on to the parent's method, and a constant of its own.
    fn lowest(&mut self, program: &mut Program<'_>) -> String {
        let shared = self
            .methods
            .iter()
            .find(|(owner, _)| *owner == Owner::Base)
            .map(|(_, function)| program.declared(function))
            .expect("`base` drew it");
        let limit = program.fresh("K");
        self.constants.push((format!("CLow::{limit}"), Ty::Int));
        let first = &self.props[0];
        // The override changes what the parent's method then reads.
        let before = match program.draw.pick(3) {
            0 => String::new(),
            1 => format!("$this->{} = {};\n", first.name, initial(first.ty)),
            _ => "$this->cNext = null;\n".to_owned(),
        };
        let written: Vec<_> = shared
            .params
            .iter()
            .map(|param| {
                let (ty, name) = (param.ty.name(), &param.name);
                match param.mode {
                    Mode::Plain => format!("{ty} ${name}"),
                    Mode::Inout => format!("inout {ty} ${name}"),
                    Mode::Default => format!("{ty} ${name} = {}", param.ty.constant()),
                    Mode::Variadic => {
                        let elem = param.ty.elem().expect("a variadic parameter is an array");
                        format!("{} ...${name}", elem.name())
                    }
                }
            })
            .collect();
        format!(
            r#"
final class CLow extends CMid {{
public const int {limit} = 9;
private readonly array<string> $own;
public function constructor({kept_ty} $r, {ty} $a) {{
    $this->own = [Core\Json::encode($a), "o"];
    parent::constructor($r, $a);
    $this->cNext = CMid::cOf();
}}
public static function cLow(): CLow {{ return new CLow({kept}, {start}); }}
public function {name}({params}): {returns} {{
{before}return parent::{name}({args});
}}
public function {greet}(string $a): string {{
    return CShape::{greet}($a) . parent::{greet}($a) . (static::{limit} as string);
}}
public function cShown(): string {{ return parent::cShown() . Core\Json::encode($this->own); }}
}}
"#,
            kept_ty = self.constructor[0].ty.name(),
            ty = first.ty.name(),
            kept = initial(self.constructor[0].ty),
            start = initial(first.ty),
            name = shared.name,
            params = written.join(", "),
            returns = shared.returns.name(),
            args = forwarded(&shared),
            greet = self.greet,
        )
    }

    /// `CHook`: a hooked string, array and number, and a `compareTo`.
    fn hooked(&mut self, program: &mut Program<'_>) -> String {
        for (ty, writable) in [(Ty::Str, true), (Ty::Strs, false), (Ty::Int, true)] {
            self.hooks.push(Prop {
                name: program.fresh("h"),
                ty,
                writable,
            });
        }
        let own: Vec<_> = self
            .hooks
            .iter()
            .map(|prop| prop.on("$this", true))
            .collect();
        let (_, method) = self.drawn(program, Owner::Hook, "public", &own);
        let [text, list, number] = &self.hooks[..] else {
            unreachable!("three hooked properties were drawn");
        };
        let (text, list, number) = (&text.name, &list.name, &number.name);
        let read = program
            .draw
            .one(&["", " . \"g\"", " . $this->cInner->cShown()"]);
        // A throw here leaves the old value, or an object half built.
        let guard = program
            .draw
            .one(&["", "if ($v == \"B7\") { throw new LogicError(\"set\"); }\n"]);
        let stored = program
            .draw
            .one(&["$v", "$v . \"s\"", "Core\\Str::reverse($v)"]);
        let got = program
            .draw
            .one(&["", "get => $this->@;\n", "get => [...$this->@, \"z\"];\n"]);
        let got = got.replace('@', list);
        format!(
            r#"
final class CHook implements Comparable {{
public string ${text} {{
    get => $this->{text}{read};
    set (string $v) {{
        {guard}$this->{text} = {stored};
    }}
}}
public array<string> ${list} {{
    {got}set (array<string> $v) {{
        $this->{list} = $v;
        $this->{list}["s"] = "set";
    }}
}}
public int ${number} {{ get => $this->{number} ^ 3; set => $value & 255; }}
public function constructor(public CBase $cInner, string $a, array<string> $b) {{
    $this->{list} = $b;
    $this->{number} = 1;
    $this->{text} = $a;
}}
public static function cOf(): CHook {{ return new CHook(CMid::cOf(), "r", ["k" => "r", "s"]); }}
{method}public function compareTo(self $other): int {{ return $this->{number} <=> $other->{number}; }}
public function cShown(): string {{
    return Core\Json::encode($this->{text}) . Core\Json::encode($this->{list}) . ($this->{number} as string);
}}
}}
"#
        )
    }

    /// `CKin`, the class a project adds below `CMid`: another constant, and an
    /// override of each kind of method, two of them with drawn bodies.
    ///
    /// No file but an entry names it. So the files of the classes above it are the
    /// same with it and without it, and a call the compiler bound to a method of
    /// `CMid` there has to be compiled again.
    fn kin(&self, program: &mut Program<'_>) -> String {
        let own = self.own();
        let mut methods = String::new();
        for (owner, function) in &self.methods {
            if matches!(owner, Owner::Shape | Owner::Base) {
                let function = program.declared(function);
                methods.push_str(&program.write_method(&function, "public", &own));
            }
        }
        format!(
            r#"
final class CKin extends CMid {{
public const string {path} = "kin";
public static function cKin(): CKin {{ return new CKin({kept}, {start}); }}
{methods}public function {greet}(string $a): string {{ return "kin" . parent::{greet}($a); }}
public function cShown(): string {{ return "K" . parent::cShown(); }}
}}
"#,
            path = self.path,
            kept = initial(self.constructor[0].ty),
            start = initial(self.constructor[1].ty),
            greet = self.greet,
        )
    }

    /// `CLib`, whose functions need the names of this program. In a project,
    /// `CLib::base` gives a copy of `CLib::$kin` where an entry has set it.
    fn library(&self, project: bool) -> String {
        let first = &self.props[0];
        let (kin, base) = if project {
            (
                "public static ?CBase $kin = null;\n",
                format!(
                    "CLib::$kin?->cWith({})?->cLink($a) ?? $a",
                    initial(first.ty)
                ),
            )
        } else {
            ("", "$a".to_owned())
        };
        let tally = if self.tools {
            r#"public static function tally(CBase $a, CBase $b, string $c): string {
    Core\ObjectMap<CBase, string> $map = new Core\ObjectMap<CBase, string>();
    return $map->cPut($a, $c) . $map->cPut($b, "2") . ($map->cSize as string);
}
"#
        } else {
            ""
        };
        format!(
            r#"
final class CLib {{
public static ?CBase $held = null;
{kin}public static function base(CBase $a): CBase {{ return {base}; }}
public static function shape(CShape $a): CShape {{ return $a; }}
public static function hold(CBase $a): string {{
    CLib::$held = $a;
    return "h";
}}
public static function dropped(string $a): string {{ return CLib::$held?->cDrop($a) ?? "none"; }}
public static function swap(inout CBase $a, {ty} $b): string {{
    $a = CMid::cMake({kept}, $b);
    return "s" . (Lib::fill("s") as string);
}}
{tally}}}
"#,
            ty = first.ty.name(),
            kept = initial(self.constructor[0].ty),
        )
    }
}

/// The `extend` block, whose members `CLib::tally` calls.
fn tools(program: &mut Program<'_>) -> String {
    let by = program.fresh("K");
    format!(
        r"
use CTools;

extend Core\ObjectMap<K, V> as CTools {{
public const int {by} = 4;
public int $cSize {{ get => ($this->count() as int) * self::{by}; }}
public function cPut(K $key, V $a): V {{
    V $old = $this->get($key) ?? $a;
    $this->set($key, $a);
    return $old;
}}
}}
"
    )
}

/// The statements. Each gives `None`, and writes nothing, where the scope has no
/// object for it.
impl Classes {
    /// A variable of one of `classes` that a statement may write.
    fn object_var(program: &mut Program<'_>, classes: &[&'static Added]) -> Option<Var> {
        program.var(|var| {
            var.writable
                && var.is_local()
                && matches!(var.ty, Ty::Added(class) if classes.contains(&class))
        })
    }

    /// The properties of `object`, and the static ones where the scope has any.
    fn parts(&self, program: &Program<'_>, object: &Var) -> Vec<Var> {
        let props = if object.ty == Ty::Added(&HOOK) {
            &self.hooks
        } else {
            &self.props
        };
        let mut parts: Vec<_> = props
            .iter()
            .map(|prop| prop.on(&object.name, object.writable))
            .collect();
        // Some anonymous functions may use no static property, and their scope
        // has none.
        if program.vars.iter().any(|var| !var.name.starts_with('$')) {
            parts.extend(self.static_vars("CBase"));
        }
        parts
    }

    /// Statements with the properties of an object in scope, or one write of a
    /// property.
    fn on_properties(&self, program: &mut Program<'_>, nested: usize) -> Option<()> {
        let object = Self::object_var(program, &[&BASE, &MID, &LOW, &HOOK])?;
        let parts = self.parts(program, &object);
        if nested == 0 {
            let writable: Vec<_> = parts.iter().filter(|part| part.writable).collect();
            let part = writable[program.draw.pick(writable.len())];
            let value = program.placed(part.ty, 2);
            program.line(&format!("{} = {value};", part.name));
            program.cut(&part.name, part.ty);
            return Some(());
        }
        let scope = program.vars.len();
        program.vars.extend_from_slice(&parts);
        program.block(nested - 1);
        program.vars.truncate(scope);
        for part in parts.iter().filter(|part| part.writable) {
            program.cut(&part.name, part.ty);
        }
        Some(())
    }

    /// A write that runs a `set` hook, the array's included.
    fn hook_write(&self, program: &mut Program<'_>) -> Option<()> {
        let object = Self::object_var(program, &[&HOOK])?;
        let prop = &self.hooks[program.draw.pick(self.hooks.len())];
        let place = format!("{}->{}", object.name, prop.name);
        let value = program.placed(prop.ty, 2);
        program.line(&format!("{place} = {value};"));
        program.cut(&place, prop.ty);
        Some(())
    }

    fn late_write(&self, program: &mut Program<'_>) -> Option<()> {
        let object = Self::object_var(program, &[&MID, &LOW])?;
        let late = self.late.as_ref()?;
        let place = format!("{}->{}", object.name, late.name);
        let value = program.placed(late.ty, 2);
        program.line(&format!("{place} = {value};"));
        program.cut(&place, late.ty);
        Some(())
    }

    /// A write of `cNext`, which can free the object it had or close a cycle.
    fn link(&self, program: &mut Program<'_>) -> Option<()> {
        let object = Self::object_var(program, &[&BASE, &MID, &LOW])?;
        let next = if program.draw.pick(3) == 0 {
            "null".to_owned()
        } else {
            let class = self.below_base(program);
            program.expr(Ty::Added(class), 2)
        };
        program.line(&format!("{}->cNext = {next};", object.name));
        Some(())
    }

    /// A block for an object whose class a test names.
    fn narrowed(&self, program: &mut Program<'_>, nested: usize) -> Option<()> {
        if nested == 0 {
            return None;
        }
        let object = Self::object_var(program, &[&BASE, &SHAPE])?;
        let class = if self.low && program.draw.pick(2) == 1 {
            &LOW
        } else {
            &MID
        };
        // The test narrows a variable of its own. An `inout` parameter of the
        // wider class takes no narrowed one, and the block may pass the object.
        let tested = program.fresh("$l");
        let name = program.fresh("$l");
        program.line(&format!(
            "{wide} {tested} = {object};\nif ({tested} is {class}) {{\n{class} {name} = {tested};",
            wide = object.ty.name(),
            object = object.name,
            class = class.name
        ));
        let scope = program.vars.len();
        program.declare(&name, Ty::Added(class), true);
        program.block(nested - 1);
        program.vars.truncate(scope);
        program.line("}");
        Some(())
    }

    /// An object replaced in a `try` by one whose constructor may throw in a
    /// `set` hook, after it wrote the other properties.
    fn half_built(&self, program: &mut Program<'_>) -> Option<()> {
        let object = Self::object_var(program, &[&HOOK])?;
        let list = &self.hooks[1].name;
        let inner = program.expr(Ty::Added(&BASE), 1);
        let text = program
            .draw
            .one(&["\"B7\"", "Core\\Str::repeat(\"B7\", 1)", "\"b\""]);
        program.line(&format!(
            "try {{\n{name} = new CHook({inner}, {text}, {name}->{list});",
            name = object.name
        ));
        program.catch("LogicError");
        program.line("}");
        program.cut(&object.name, object.ty);
        Some(())
    }

    /// A loop that replaces an object by a changed copy, linked to the old one.
    fn chain(&self, program: &mut Program<'_>) -> Option<()> {
        let object = Self::object_var(program, &[&BASE, &MID, &LOW])?;
        let count = program.fresh("$i");
        program.repeated += 1;
        let value = program.placed(self.props[0].ty, 1);
        program.line(&format!(
            "for (int {count} = 0; {count} < 3; {count}++) {{\n\
             {name} = {name}->cWith({value})->cLink({name});",
            name = object.name
        ));
        program.cut(&object.name, object.ty);
        program.repeated -= 1;
        program.line("}");
        Some(())
    }
}

/// The expressions.
impl Classes {
    /// The classes this program has.
    fn classes(&self) -> Vec<&'static Added> {
        let mut all = vec![&MID, &BASE, &SHAPE];
        if self.low {
            all.push(&LOW);
        }
        if !self.hooks.is_empty() {
            all.push(&HOOK);
        }
        all
    }

    /// One of the classes this program has.
    fn class(&self, program: &mut Program<'_>) -> &'static Added {
        let all = self.classes();
        all[program.draw.pick(all.len())]
    }

    /// `CBase` or a class below it.
    fn below_base(&self, program: &mut Program<'_>) -> &'static Added {
        let all: [&'static Added; 3] = [&MID, &BASE, if self.low { &LOW } else { &MID }];
        all[program.draw.pick(all.len())]
    }

    /// An object whose own type is exactly `class`.
    fn object(&self, program: &mut Program<'_>, class: &'static Added, depth: usize) -> String {
        let choice = program.draw.pick(6);
        if depth == 0 || choice == 0 {
            return class.constant.to_owned();
        }
        let below = depth - 1;
        if choice == 1 {
            let of = program.expr(Ty::Added(class), below);
            return format!("(clone {of})");
        }
        if class == &HOOK {
            let params = [
                plain("cInner".to_owned(), Ty::Added(&BASE)),
                plain("a".to_owned(), Ty::Str),
                plain("b".to_owned(), Ty::Strs),
            ];
            return Self::created(program, "CHook", &params, below);
        }
        if class == &SHAPE {
            let of = self.below_base(program);
            let of = program.expr(Ty::Added(of), below);
            return format!("CLib::shape({of})");
        }
        if choice == 2 {
            let of = program.expr(Ty::Added(class), below);
            let value = program.placed(self.props[0].ty, below);
            return format!("{of}->cWith({value})");
        }
        if choice == 3 {
            let of = program.expr(Ty::Added(class), below);
            let next = self.below_base(program);
            let next = program.expr(Ty::Added(next), below);
            return format!("{of}->cLink({next})");
        }
        if class == &BASE {
            if choice == 4 {
                let of = self.below_base(program);
                let of = program.expr(Ty::Added(of), below);
                let other = program.expr(Ty::Added(&BASE), below);
                return format!("({of}->cNext ?? {other})");
            }
            let of = if self.low { &LOW } else { &MID };
            let of = program.expr(Ty::Added(of), below);
            return format!("CLib::base({of})");
        }
        if choice == 4 {
            let kept = program.placed(self.constructor[0].ty, below);
            let start = program.placed(self.constructor[1].ty, below);
            return format!("{}::cMake({kept}, {start})", class.name);
        }
        if class == &LOW {
            // Its parameters have names of their own.
            let mut params = self.constructor.clone();
            "r".clone_into(&mut params[0].name);
            "a".clone_into(&mut params[1].name);
            return Self::created(program, "CLow", &params, below);
        }
        Self::created(program, "CMid", &self.constructor, below)
    }

    /// `(new class(…))`.
    fn created(program: &mut Program<'_>, class: &str, params: &[Param], depth: usize) -> String {
        let args = program
            .args_of(&constructor(params), depth)
            .expect("no parameter is `inout`");
        format!("(new {class}({args}))")
    }

    /// A call of a drawn method that returns `ty`. A later argument can replace
    /// the variable the receiver was read from.
    fn call(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        let fitting: Vec<_> = self
            .methods
            .iter()
            .filter(|(_, function)| function.returns == ty)
            .collect();
        if fitting.is_empty() {
            return None;
        }
        let (owner, function) = fitting[program.draw.pick(fitting.len())];
        let below = depth.saturating_sub(1);
        let on = match owner {
            Owner::Static => {
                let class = program.draw.one(&["CBase", "CMid"]);
                let args = program.args_of(function, below)?;
                return Some(format!("{class}::{}({args})", function.name));
            }
            Owner::Hook => &HOOK,
            Owner::Shape if program.draw.pick(2) == 1 => &SHAPE,
            Owner::Shape | Owner::Base => self.below_base(program),
        };
        let on = program.expr(Ty::Added(on), below);
        let args = program.args_of(function, below)?;
        Some(format!("{on}->{}({args})", function.name))
    }

    /// An expression of `ty` drawn with the properties of an object in scope.
    fn on_part(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        let object = program.var(
            |var| matches!(var.ty, Ty::Added(class) if [&BASE, &MID, &LOW, &HOOK].contains(&class)),
        )?;
        let parts = self.parts(program, &object);
        let scope = program.vars.len();
        program.vars.extend(parts);
        let value = program.expr(ty, depth);
        program.vars.truncate(scope);
        Some(value)
    }

    /// The `lateinit` property behind its test.
    fn late_read(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        let late = self.late.as_ref().filter(|late| late.ty == ty)?;
        let object = program
            .var(|var| matches!(var.ty, Ty::Added(class) if [&MID, &LOW].contains(&class)))?;
        let other = program.expr(ty, depth);
        let place = format!("{}->{}", object.name, late.name);
        Some(format!("(isinit({place}) ? {place} : {other})"))
    }

    /// A class constant of `ty`.
    fn constant(&self, program: &mut Program<'_>, ty: Ty) -> Option<String> {
        let fitting: Vec<_> = self.constants.iter().filter(|(_, of)| *of == ty).collect();
        if fitting.is_empty() {
            return None;
        }
        Some(fitting[program.draw.pick(fitting.len())].0.clone())
    }

    fn str(&self, program: &mut Program<'_>, depth: usize) -> String {
        let below = depth.saturating_sub(1);
        let choice = program.draw.pick(10);
        if choice == 0 {
            let class = self.class(program);
            let of = program.expr(Ty::Added(class), below);
            return format!("{of}->cShown()");
        }
        // One operand reads an object, and a later one replaces the variable.
        if choice <= 3
            && program.closures == 0
            && let Some(object) = Self::object_var(program, &[&BASE, &MID, &LOW])
        {
            let name = &object.name;
            let first = &self.props[0];
            let read = match program.draw.pick(3) {
                0 => format!("Core\\Json::encode({name}->{})", first.name),
                1 => format!("{name}->cShown()"),
                _ => format!("Core\\Json::encode({name}->cNext?->{})", first.name),
            };
            if object.ty == Ty::Added(&BASE) && program.draw.pick(2) == 1 {
                let start = program.placed(first.ty, below);
                return format!("({read} . CLib::swap(inout {name}, {start}) . {name}->cShown())");
            }
            let value = program.expr(object.ty, below);
            return format!("({read} . ({name} = {value})->cShown())");
        }
        let class = self.below_base(program);
        let of = program.expr(Ty::Added(class), below);
        let text = program.expr(Ty::Str, below);
        match choice {
            1 | 4 => format!("{of}->{}({text})", self.greet),
            // The method frees the last reference to its own object.
            2 | 5 => format!("(CLib::hold({of}) . CLib::dropped({text}))"),
            3 | 6 => format!("({of} as string)"),
            7 => format!("({of}->cNext?->{}({text}) ?? \"none\")", self.greet),
            8 if self.tools => {
                let other = program.expr(Ty::Added(&BASE), below);
                format!("CLib::tally({of}, {other}, {text})")
            }
            8 => format!("({of} . {text})"),
            _ => format!("(({}::class as string) . {text})", class.name),
        }
    }

    fn int(&self, program: &mut Program<'_>, depth: usize) -> String {
        let below = depth.saturating_sub(1);
        if !self.hooks.is_empty() && program.draw.pick(2) == 1 {
            let left = program.expr(Ty::Added(&HOOK), below);
            let right = program.expr(Ty::Added(&HOOK), below);
            return format!("({left} <=> {right})");
        }
        let class = self.class(program);
        let of = program.expr(Ty::Added(class), below);
        format!("(Core\\Str::length({of}->cShown()) as int)")
    }

    fn bool(&self, program: &mut Program<'_>, depth: usize) -> String {
        let below = depth.saturating_sub(1);
        match program.draw.pick(5) {
            1 => {
                let class = if self.low { &LOW } else { &MID };
                let of = program.expr(Ty::Added(class), below);
                let late = self.late.as_ref().expect("`members` drew it");
                format!("isinit({of}->{})", late.name)
            }
            2 => {
                let op = program.draw.one(&["==", "!="]);
                let left = program.expr(Ty::Added(&BASE), below);
                let right = program.expr(Ty::Added(&BASE), below);
                format!("({left} {op} {right})")
            }
            3 if !self.hooks.is_empty() => {
                let op = program.draw.one(&["<", ">="]);
                let left = program.expr(Ty::Added(&HOOK), below);
                let right = program.expr(Ty::Added(&HOOK), below);
                format!("({left} {op} {right})")
            }
            4 => {
                let of = program.expr(Ty::Added(&BASE), below);
                format!("({of}->cNext == null)")
            }
            _ => {
                let class = if self.low { "CLow" } else { "CMid" };
                let of = program.expr(Ty::Added(&SHAPE), below);
                // The call keeps a tested variable from being narrowed.
                format!("(CLib::shape({of}) is {class})")
            }
        }
    }
}
