//! The tasks of a generated program: groups of `Core\Task::all` and
//! `Core\Task::map`, channels between tasks, deferred work, and three classes
//! whose objects go into and out of a task.
//!
//! **No output depends on the order the tasks run in.** Four rules make that so,
//! and every form here follows them:
//!
//! - A child writes no output and no static property, and calls no function of
//!   `Fns` and no other family. A function of `Fns` does all of that, and it may
//!   wait in a group of its own, which lets a sibling run between two of its
//!   statements. So [`isolated`] hides them all while a child is drawn, and a
//!   body is [`body`] and not `closure_body` with statements, which prints. The
//!   one exception is the constant of a type an earlier family added. Its
//!   constructor cannot wait, because no such family can write a task in it.
//! - Where a child waits, at most one child of its group has a drawn expression.
//!   A drawn expression may throw, and the first throw of a group ends it. The
//!   others have forms that cannot throw.
//! - Two consumers of one channel give numbers, and the program prints the sum.
//! - An object that one child changes is read by no other child.
//!
//! **No program waits for ever.** Every channel a `foreach` reads is closed by
//! its sender, or the group ends through a throw or a deadline. A group with a
//! `limit` has no child that waits for a sibling. Outside a group, a program
//! sends only while the channel has room, and never after `close`, because
//! either would end the program.
//!
//! A deadline is ten minutes, which no program reaches, or one millisecond over a
//! child that never ends. So neither result depends on the clock.

use super::{Added, Program, Ty, Var};

/// An object that a child may receive, change and return.
static BOX: Added = Added {
    name: "TBox",
    constant: "new TBox(\"c\", [\"r\"])",
    elem: None,
    shown: "@->text()",
    grows: true,
};

static BOXES: Added = Added {
    name: "array<TBox>",
    constant: "TJobs::boxes()",
    elem: Some(Ty::Added(&BOX)),
    shown: "TJobs::texts(@)",
    grows: true,
};

/// An object with a channel in a property. It sends only while there is room, so
/// values stay in the queue between two statements, or until the object is freed.
static QUEUE: Added = Added {
    name: "TQueue",
    constant: "new TQueue()",
    elem: None,
    shown: "@->state()",
    grows: false,
};

const A_BOX: Ty = Ty::Added(&BOX);
const A_QUEUE: Ty = Ty::Added(&QUEUE);

/// The types a channel carries, each with the type of an array of them.
const CARRIED: [(Ty, Ty); 6] = [
    (Ty::Strs, Ty::TextRows),
    (Ty::Str, Ty::Strs),
    (A_BOX, Ty::Added(&BOXES)),
    (Ty::Ints, Ty::Rows),
    (Ty::MaybeStr, Ty::MaybeStrs),
    (Ty::Int, Ty::Ints),
];

/// The classes whose text is the same in every program.
const FIXED: &str = r#"
final class TBox {
    public string $name;
    public array<string> $items;

    public function constructor(string $name, array<string> $items) {
        $this->items = $items;
        $this->name = $name;
    }

    public function take(): array<string> {
        array<string> $was = $this->items;
        $this->items = [];
        return $was;
    }

    public function text(): string {
        return $this->name . Core\Json::encode($this->items);
    }
}

final class TFail extends RuntimeError {
    public array<string> $left;

    public function constructor(string $message, array<string> $left) {
        $this->left = $left;
        parent::constructor($message);
    }
}
"#;

/// The tasks of one program.
#[derive(Default)]
pub(super) struct Tasks {
    /// The types of the families before this one, whose values a child may give
    /// back.
    moved: Vec<Ty>,
    /// The type `TQueue` carries, and the array of it. `None` before
    /// `declare`.
    queued: Option<(Ty, Ty)>,
}

/// Runs `draw` with only what a child may use: the variables around it, which it
/// may not write, and neither a static property, a function of `Fns` nor another
/// family.
fn isolated<T>(program: &mut Program<'_>, draw: impl FnOnce(&mut Program<'_>) -> T) -> T {
    let families = std::mem::take(&mut program.families);
    let functions = std::mem::take(&mut program.functions);
    let vars = program.vars.clone();
    program.vars.retain(|var| var.name.starts_with('$'));
    program.closures += 1;
    let drawn = draw(program);
    program.closures -= 1;
    program.vars = vars;
    program.functions = functions;
    program.families = families;
    drawn
}

/// A value of `ty` for a position in a child that declares the type. No family is
/// in scope there, so the objects are written here.
fn made(program: &mut Program<'_>, ty: Ty, depth: usize) -> String {
    if (ty != A_BOX && ty != Ty::Added(&BOXES)) || program.draw.pick(3) == 0 {
        return program.placed(ty, depth);
    }
    let name = program.expr(Ty::Str, depth);
    let items = program.placed(Ty::Strs, depth);
    if ty == A_BOX {
        return format!("new TBox({name}, {items})");
    }
    let other = program.leaf(A_BOX);
    format!("[\"k\" => new TBox({name}, {items}), {other}]")
}

/// A value of `ty` in a child that must not throw: a variable or a constant.
fn plain(program: &mut Program<'_>, ty: Ty) -> String {
    isolated(program, |program| program.leaf(ty))
}

/// The body of a child after its `=>`, with `params` in scope: an expression, or
/// a block with a variable of its own that the result reads and may free.
fn body(program: &mut Program<'_>, params: &[Var], returns: Ty, depth: usize) -> String {
    // The parser stops at 96 nested levels, so a child deep in an expression has
    // no block.
    let deep = depth == 0 || program.closures > 0;
    isolated(program, |program| {
        program.vars.extend_from_slice(params);
        let ty = match program.draw.pick(5) {
            _ if deep => return made(program, returns, depth),
            0 | 1 => return made(program, returns, depth),
            2 => returns,
            3 => Ty::Strs,
            _ => Ty::TextRows,
        };
        let value = made(program, ty, depth);
        let name = program.fresh("$o");
        let change = if program.draw.pick(2) == 1 {
            changed(&name, ty)
        } else {
            String::new()
        };
        program.vars.truncate(program.vars.len() - params.len());
        let mut scope = params.to_vec();
        scope.push(Var {
            name: name.clone(),
            ty,
            writable: true,
        });
        let rest = program.closure_body(&scope, Some(returns), 0, false);
        let rest = rest
            .strip_prefix("{\n")
            .expect("a body starts with its brace");
        format!("{{\n{} {name} = {value};\n{change}{rest}", ty.name())
    })
}

/// A statement that gives the variable `name` another value, or nothing for a type
/// without one here. It never changes the object of a [`BOX`], which another task
/// may have by then.
fn changed(name: &str, ty: Ty) -> String {
    match ty {
        Ty::Str => format!("{name} .= \"n\";\n"),
        Ty::Int => format!("{name} = {name} ^ 5;\n"),
        Ty::MaybeStr => format!("{name} = null;\n"),
        Ty::Strs => format!("{name}[] = \"n\";\n"),
        Ty::Ints => format!("{name}[] = 8;\n"),
        Ty::TextRows => format!("{name}[\"k\"] = [\"n\"];\n"),
        _ if ty == A_BOX => format!("{name} = new TBox(\"n\", [\"n\"]);\n"),
        _ => String::new(),
    }
}

/// What a consumer does with a value it received, in a form that cannot throw. An
/// object is changed itself, so the sender's variable shows the change after the
/// join. It stops at a few entries, because a loop may send the object again.
fn received(name: &str, ty: Ty) -> String {
    if ty == A_BOX {
        return format!(
            "if (Core\\Arr::count({name}->items) < 5) {{ {name}->items[] = \"c\"; }}\n"
        );
    }
    if ty == Ty::MaybeStr {
        // The only change of one is a loss of the value.
        return String::new();
    }
    changed(name, ty)
}

/// The options of a group in which no child waits for another.
fn options(program: &mut Program<'_>) -> &'static str {
    program.draw.one(&[
        "",
        ", {limit: 2}",
        ", {limit: 1, deadline: 600s}",
        ", {deadline: 600s}",
    ])
}

/// `var $c = new Core\Task\Channel<…>(…);`, and the name of the variable.
fn channel(program: &mut Program<'_>, elem: Ty) -> String {
    let name = program.fresh("$c");
    let capacity = program.draw.one(&["1", "2", "4"]);
    program.line(&format!(
        "var {name} = new Core\\Task\\Channel<{}>({capacity});",
        elem.name()
    ));
    name
}

/// A child that sends to `channel` and closes it. It reads and changes its own
/// variable between two sends. Only a `drawn` one may throw.
fn sender(program: &mut Program<'_>, channel: &str, (elem, all): (Ty, Ty), drawn: bool) -> String {
    let (first, rest) = if drawn {
        isolated(program, |program| {
            (made(program, elem, 2), made(program, all, 1))
        })
    } else {
        (plain(program, elem), plain(program, all))
    };
    let own = program.fresh("$o");
    let list = program.fresh("$o");
    let value = program.fresh("$v");
    let change = changed(&own, elem);
    // A second `close` does nothing.
    let close = format!("{channel}->close();\n").repeat(1 + program.draw.pick(2));
    format!(
        "fn(): {name} => {{\n{name} {own} = {first};\n{channel}->send({own});\n{change}\
         {channel}->send({own});\n{} {list} = {rest};\n\
         foreach ({list} as {name} {value}) {{ {channel}->send({value}); }}\n\
         {close}return {own};\n}}",
        all.name(),
        name = elem.name(),
    )
}

/// A child that gives every value of `channels` back, each changed first.
fn collector(program: &mut Program<'_>, channels: &[&str], (elem, all): (Ty, Ty)) -> String {
    let got = program.fresh("$o");
    let mut text = format!("fn(): {all} => {{\n{all} {got} = [];\n", all = all.name());
    for channel in channels {
        let value = program.fresh("$v");
        let change = received(&value, elem);
        text.push_str(&format!(
            "foreach ({channel} as {} {value}) {{\n{change}{got}[] = {value};\n}}\n",
            elem.name()
        ));
    }
    text.push_str(&format!("return {got};\n}}"));
    text
}

/// A child that gives the length of every value it received.
fn counter(program: &mut Program<'_>, channel: &str, elem: Ty) -> String {
    let count = program.fresh("$o");
    let value = program.fresh("$v");
    let shown = elem.shown(&value);
    format!(
        "fn(): int => {{\nint {count} = 0;\nforeach ({channel} as {} {value}) {{ \
         {count} += Core\\Str::length({shown}) as int; }}\nreturn {count};\n}}",
        elem.name()
    )
}

/// Tasks with channels between them.
fn pipe(program: &mut Program<'_>) {
    let carried = CARRIED[program.draw.pick(CARRIED.len())];
    let (elem, all) = carried;
    let one = channel(program, elem);
    let send = sender(program, &one, carried, true);
    let kind = program.draw.pick(4);
    let mut fields = match kind {
        0 => vec![
            ("b", send),
            ("a", collector(program, &[one.as_str()], carried)),
        ],
        // A second task between the two.
        1 => {
            let two = channel(program, elem);
            let value = program.fresh("$v");
            let change = received(&value, elem);
            let between = format!(
                "fn(): void => {{\nforeach ({one} as {} {value}) {{\n{change}\
                 {two}->send({value});\n}}\n{two}->close();\n}}",
                elem.name()
            );
            vec![
                ("b", send),
                ("c", between),
                ("a", collector(program, &[two.as_str()], carried)),
            ]
        }
        // Two senders. The second one waits until the first channel is read.
        2 => {
            let two = channel(program, elem);
            let other = sender(program, &two, carried, false);
            vec![
                ("b", send),
                ("c", other),
                (
                    "a",
                    collector(program, &[one.as_str(), two.as_str()], carried),
                ),
            ]
        }
        _ => vec![
            ("b", send),
            ("a", counter(program, &one, elem)),
            ("c", counter(program, &one, elem)),
        ],
    };
    // A consumer that starts first waits on an empty channel.
    if program.draw.pick(2) == 1 {
        fields.reverse();
    }
    let fields: Vec<String> = fields
        .into_iter()
        .map(|(name, job)| format!("{name}: {job}"))
        .collect();
    let group = program.fresh("$t");
    program.line(&format!(
        "var {group} = Core\\Task::all({{\n{},\n}});",
        fields.join(",\n")
    ));
    let (ty, result) = if kind == 3 {
        (Ty::Int, format!("{group}->a + {group}->c"))
    } else {
        (all, format!("{group}->a"))
    };
    taken(program, ty, &result);
    if program.draw.pick(2) == 1 {
        taken(program, elem, &format!("{group}->b"));
    }
}

/// A new variable of `ty` with the value `from`.
fn taken(program: &mut Program<'_>, ty: Ty, from: &str) {
    let name = program.fresh("$l");
    program.line(&format!("{} {name} = {from};", ty.name()));
    program.declare(&name, ty, true);
}

/// A channel without a task: it is filled while it has room, and then read,
/// read in part, or freed with its values.
fn buffered(program: &mut Program<'_>, nested: usize) {
    let (elem, _) = CARRIED[program.draw.pick(CARRIED.len())];
    let name = program.fresh("$c");
    program.line(&format!(
        "var {name} = new Core\\Task\\Channel<{}>(3);",
        elem.name()
    ));
    for _ in 0..=program.draw.pick(3) {
        let value = program.placed(elem, 2);
        program.line(&format!("{name}->send({value});"));
    }
    let end = program.draw.pick(4);
    if end == 3 {
        return;
    }
    program.line(&format!("{name}->close();"));
    if end == 2 {
        let first = program.fresh("$v");
        let shown = elem.shown(&first);
        program.line(&format!(
            "foreach ({name} as {} {first}) {{\necho {shown}, \"\\n\";\nbreak;\n}}",
            elem.name()
        ));
    }
    let value = program.fresh("$v");
    program.line(&format!("foreach ({name} as {} {value}) {{", elem.name()));
    let shown = elem.shown(&value);
    program.line(&format!("echo {shown}, \"\\n\";"));
    if nested > 0 {
        let scope = program.vars.len();
        program.declare(&value, elem, true);
        program.repeat(nested);
        program.vars.truncate(scope);
    }
    program.line("}");
}

/// A group that ends through a throw or a deadline, in a `try`. The other child
/// of a `Core\Task::all` waits on a channel by then, with a value of its own.
fn failed(program: &mut Program<'_>) {
    let kind = program.draw.pick(5);
    let message = plain(program, Ty::Str);
    let left = plain(program, Ty::Strs);
    let value = program.fresh("$v");
    let own = program.fresh("$o");
    program.line("try {");
    let class = match kind {
        // One entry of many throws.
        0 => {
            let array = program.expr(Ty::Strs, 2);
            let key = program.fresh("$k");
            let name = program.fresh("$l");
            program.line(&format!(
                "array<string> {name} = Core\\Task::map({array}, \
                 fn(string {value}, string {key}): string => {{\n\
                 if ({key} == \"0\") {{ throw new TFail({value}, {left}); }}\nreturn {value};\n}});\n\
                 echo Core\\Json::encode({name}), \"\\n\";"
            ));
            "TFail"
        }
        1 => {
            program.line(&format!(
                "echo Core\\Json::encode(Core\\Task::map({left}, \
                 fn(string {value}): string => {value}, {{limit: 0}})), \"\\n\";"
            ));
            "LogicError"
        }
        _ => {
            let queue = channel(program, Ty::Strs);
            let waits = if program.draw.pick(2) == 0 {
                // The channel is empty and stays open.
                format!("foreach ({queue} as array<string> {value}) {{ {own} = {value}; }}")
            } else {
                // More values than the channel has room for.
                format!(
                    "for (int {value} = 0; {value} < 6; {value}++) {{ \
                     {queue}->send({own}); {own}[] = \"p\"; }}"
                )
            };
            let waits = format!("a: fn(): void => {{\narray<string> {own} = {left};\n{waits}\n}}");
            if kind == 2 {
                program.line(&format!(
                    "Core\\Task::all({{\n{waits},\n}}, {{deadline: 1ms}});"
                ));
                "TimeoutError"
            } else {
                let throws = format!("b: fn(): int => {{ throw new TFail({message}, {left}); }}");
                let (one, two) = if program.draw.pick(2) == 0 {
                    (waits, throws)
                } else {
                    (throws, waits)
                };
                program.line(&format!("Core\\Task::all({{\n{one},\n{two},\n}});"));
                "TFail"
            }
        }
    };
    let error = program.fresh("$e");
    program.line(&format!(
        "}} catch ({class} {error}) {{\necho \"{class}\\n\";"
    ));
    if class == "TFail" {
        program.line(&format!(
            "echo {error}->message, Core\\Json::encode({error}->left), \"\\n\";"
        ));
        if let Some(var) = program.target(Ty::Strs) {
            program.line(&format!("{} = {error}->left;", var.name));
            program.cut(&var.name, var.ty);
        }
    }
    program.line("}");
}

/// A group in each child of a group. Every child waits, so none has a drawn
/// expression.
fn groups(program: &mut Program<'_>) {
    let (elem, row, all, tail) = if program.draw.pick(2) == 0 {
        ("string", Ty::Strs, Ty::TextRows, ". \"i\"")
    } else {
        ("int", Ty::Ints, Ty::Rows, "^ 1")
    };
    let source = program.expr(all, 2);
    let outer = program.fresh("$v");
    let inner = program.fresh("$v");
    let group = program.fresh("$t");
    let limit = options(program);
    let row = row.name();
    taken(
        program,
        all,
        &format!(
            "Core\\Task::map({source}, fn({row} {outer}): {row} => {{\n\
             var {group} = Core\\Task::all({{\n\
             a: fn(): {row} => Core\\Task::map({outer}, fn({elem} {inner}): {elem} => ({inner} {tail})),\n\
             b: fn(): {row} => {outer},\n}});\n\
             return [...{group}->a, ...{group}->b];\n}}{limit})"
        ),
    );
}

/// An array variable replaced by the result of a group over its own entries.
fn replaced(program: &mut Program<'_>) {
    let Some(var) = program.var(|var| var.writable && Ty::ARRAYS.contains(&var.ty)) else {
        return;
    };
    let elem = var.ty.elem().expect("the filter takes arrays alone");
    let value = parameter(program, elem);
    let job = body(program, std::slice::from_ref(&value), elem, 2);
    let limit = options(program);
    program.line(&format!(
        "{name} = Core\\Task::map({name}, fn({ty} {}): {ty} => {job}{limit});",
        value.name,
        name = var.name,
        ty = elem.name(),
    ));
    program.cut(&var.name, var.ty);
}

/// A parameter of a child, which owns it.
fn parameter(program: &mut Program<'_>, ty: Ty) -> Var {
    Var {
        name: program.fresh("$v"),
        ty,
        writable: true,
    }
}

/// `Core\Task::map` with a result of the array type `ty`, or `None` for another
/// type.
fn mapped(program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
    let returns = ty.elem()?;
    let (elem, all) = CARRIED[program.draw.pick(CARRIED.len())];
    let array = program.expr(all, depth);
    if elem == Ty::Str && returns == Ty::Str && program.draw.pick(3) == 0 {
        let limit = options(program);
        return Some(format!("Core\\Task::map({array}, TJobs::each{limit})"));
    }
    let mut params = vec![parameter(program, elem)];
    if program.draw.pick(3) == 2 {
        params.push(parameter(program, Ty::Str));
    }
    let job = body(program, &params, returns, depth);
    let list: Vec<String> = params
        .iter()
        .map(|var| format!("{} {}", var.ty.name(), var.name))
        .collect();
    let limit = options(program);
    Some(format!(
        "Core\\Task::map({array}, fn({}): {} => {job}{limit})",
        list.join(", "),
        returns.name()
    ))
}

/// The result of a function that a parameter of type `callable` takes, which is
/// `mixed` before the cast. A text cast out of `mixed` is tainted, so of an array
/// only the count is read, and a string is not written here.
fn loose(program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
    let of = match ty {
        Ty::Bool | Ty::Float => ty,
        Ty::Int => [Ty::Int, Ty::Strs, Ty::TextRows][program.draw.pick(3)],
        _ => return None,
    };
    let job = body(program, &[], of, depth);
    let name = of.name();
    let cast = format!("(TJobs::loose(fn(): {name} => {job}) as {name})");
    Some(if of == ty {
        cast
    } else {
        format!("(Core\\Arr::count({cast}) as int)")
    })
}

impl Tasks {
    /// A type for the result of a child that does not wait.
    fn result(&self, program: &mut Program<'_>) -> Ty {
        if !self.moved.is_empty() && program.draw.pick(4) == 3 {
            return self.moved[program.draw.pick(self.moved.len())];
        }
        Ty::ALL[program.draw.pick(Ty::ALL.len())]
    }

    /// The field `a` of a group, whose type is `ty`.
    fn field(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> String {
        let job = body(program, &[], ty, depth);
        let mut fields = vec![format!("a: fn(): {} => {job}", ty.name())];
        match program.draw.pick(4) {
            0 => {}
            1 => fields.push("b: TJobs::fixed".to_owned()),
            _ => {
                let other = self.result(program);
                let job = body(program, &[], other, depth);
                fields.push(format!("b: fn(): {} => {job}", other.name()));
            }
        }
        if program.draw.pick(2) == 1 {
            fields.reverse();
        }
        let limit = options(program);
        format!("Core\\Task::all({{{}}}{limit})->a", fields.join(", "))
    }

    /// A group whose two results become variables. The functions are written in
    /// the call or in variables. One variable of the program may be emptied
    /// between those and the group, so a function may have its last copy.
    fn gathered(&self, program: &mut Program<'_>) {
        let one = self.result(program);
        let two = self.result(program);
        let first = format!("fn(): {} => {}", one.name(), body(program, &[], one, 2));
        let second = format!("fn(): {} => {}", two.name(), body(program, &[], two, 2));
        let group = program.fresh("$t");
        let limit = options(program);
        let place = program.draw.pick(3);
        let jobs = match place {
            0 => format!("{{a: {first}, b: {second}}}"),
            1 => {
                let left = program.fresh("$j");
                let right = program.fresh("$j");
                program.line(&format!("var {left} = {first};\nvar {right} = {second};"));
                format!("{{a: {left}, b: {right}}}")
            }
            _ => {
                let shape = program.fresh("$j");
                program.line(&format!("var {shape} = {{a: {first}, b: {second}}};"));
                shape
            }
        };
        if place > 0
            && let Some(var) = program
                .var(|var| var.writable && (Ty::ARRAYS.contains(&var.ty) || var.ty == Ty::Str))
        {
            let empty = if var.ty == Ty::Str { "\"\"" } else { "[]" };
            program.line(&format!("{} = {empty};", var.name));
        }
        program.line(&format!("var {group} = Core\\Task::all({jobs}{limit});"));
        taken(program, one, &format!("{group}->a"));
        taken(program, two, &format!("{group}->b"));
        // The group's own copy is read after a write of the variable.
        if matches!(one, Ty::Strs | Ty::Ints | Ty::TextRows | Ty::Str) {
            let name = program.vars[program.vars.len() - 2].name.clone();
            let change = changed(&name, one);
            let shown = one.shown(&format!("{group}->a"));
            program.line(&format!("{change}echo {shown}, \"\\n\";"));
        }
    }

    /// A statement on a variable of one of the two classes, or a new variable.
    fn object(&self, program: &mut Program<'_>) {
        if program.draw.pick(2) == 0 {
            let Some(var) = program.target(A_BOX) else {
                return program.local(A_BOX, 2);
            };
            let name = &var.name;
            match program.draw.pick(3) {
                0 => {
                    let value = program.expr(Ty::Str, 2);
                    program.line(&format!("{name}->items[] = {value};"));
                }
                1 => return taken(program, Ty::Strs, &format!("{name}->take()")),
                _ => {
                    let value = program.expr(Ty::Str, 2);
                    program.line(&format!(
                        "{name} = new TBox({name}->name . {value}, {name}->take());"
                    ));
                }
            }
            return program.cut(name, A_BOX);
        }
        let Some(var) = program.target(A_QUEUE) else {
            return program.local(A_QUEUE, 2);
        };
        let (elem, all) = self.queued.expect("a statement comes after `declare`");
        if program.draw.pick(3) == 2 {
            return taken(program, all, &format!("{}->end()", var.name));
        }
        let value = program.placed(elem, 2);
        program.line(&format!(
            "echo {}->put({value}) ? \"sent\" : \"full\", \"\\n\";",
            var.name
        ));
    }

    /// A read of one of the two classes that gives `ty`. In an anonymous function
    /// it changes no object, as it writes no variable there.
    fn read(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        let outside = program.closures == 0;
        match ty {
            Ty::Int => Some(format!("{}->state()", program.leaf(A_QUEUE))),
            Ty::Str => {
                let member = program.draw.one(&["text()", "name"]);
                Some(format!("{}->{member}", program.leaf(A_BOX)))
            }
            Ty::Strs => {
                let member = if outside {
                    program.draw.one(&["items", "take()"])
                } else {
                    "items"
                };
                Some(format!("{}->{member}", program.leaf(A_BOX)))
            }
            Ty::Bool if outside => {
                let (elem, _) = self.queued?;
                let queue = program.leaf(A_QUEUE);
                let value = program.placed(elem, depth);
                Some(format!("{queue}->put({value})"))
            }
            _ => None,
        }
    }

    /// `TQueue`, which carries the drawn type, and `TJobs`.
    fn classes(program: &mut Program<'_>, (elem, all): (Ty, Ty)) -> String {
        let room = 1 + program.draw.pick(3);
        let each = [parameter(program, Ty::Str), parameter(program, Ty::Str)];
        // The scope still has the variables of the declaration before this one.
        program.vars.clear();
        let fixed = isolated(program, |program| program.placed(Ty::Strs, 2));
        let result = isolated(program, |program| {
            program.vars.extend_from_slice(&each);
            program.expr(Ty::Str, 2)
        });
        let [value, key] = each.map(|var| var.name);
        format!(
            r#"
final class TQueue {{
    private Core\Task\Channel<{elem}> $chan;
    private int $room = {room};
    private bool $open = true;

    public function constructor() {{
        $this->chan = new Core\Task\Channel<{elem}>({room});
    }}

    public function put({elem} $value): bool {{
        if (!$this->open || $this->room == 0) {{ return false; }}
        $this->room = $this->room - 1;
        $this->chan->send($value);
        return true;
    }}

    public function end(): {all} {{
        $this->open = false;
        $this->chan->close();
        {all} $got = [];
        foreach ($this->chan as {elem} $value) {{ $got[] = $value; }}
        return $got;
    }}

    public function state(): int {{
        return $this->open ? $this->room : -1;
    }}
}}

final class TJobs {{
    public static function boxes(): array<TBox> {{
        return ["k" => new TBox("c", ["r"])];
    }}

    public static function texts(array<TBox> $boxes): string {{
        string $all = "";
        foreach ($boxes as string $key => TBox $box) {{ $all .= $key . "=" . $box->text() . ";"; }}
        return $all;
    }}

    public static function each(string {value}, string {key}): string {{
        return {result};
    }}

    public static function fixed(): array<string> {{
        return {fixed};
    }}

    public static function loose(callable $job): mixed {{
        return Core\Task::all({{a: $job}})->a;
    }}
}}
"#,
            elem = elem.name(),
            all = all.name(),
        )
    }
}

impl super::Family for Tasks {
    fn declare(&mut self, program: &mut Program<'_>) -> String {
        self.moved.clone_from(&program.added);
        let carried = CARRIED[program.draw.pick(CARRIED.len())];
        let classes = Self::classes(program, carried);
        self.queued = Some(carried);
        self.moved.push(A_BOX);
        program.add_type(&BOX);
        program.add_type(&BOXES);
        program.add_type(&QUEUE);
        format!("{FIXED}{classes}")
    }

    fn statement(&self, program: &mut Program<'_>, nested: usize) {
        match program.draw.pick(14) {
            0 | 1 => self.gathered(program),
            2..=4 => pipe(program),
            5 | 6 => buffered(program, nested),
            7 | 8 => failed(program),
            9 => groups(program),
            10 => replaced(program),
            11 => {
                let text = isolated(program, |program| program.expr(Ty::Str, 2));
                let deadline = program.draw.one(&["", ", {deadline: 600s}"]);
                program.line(&format!(
                    "Core\\Task::runAfterResponse(fn(): void => {{ echo {text}, \"\\n\"; }}{deadline});"
                ));
            }
            _ => self.object(program),
        }
    }

    fn expr(&self, program: &mut Program<'_>, ty: Ty, depth: usize) -> Option<String> {
        if ty == A_QUEUE {
            return Some("(new TQueue())".to_owned());
        }
        if ty == A_BOX && program.draw.pick(3) != 0 {
            let name = program.expr(Ty::Str, depth);
            let items = program.placed(Ty::Strs, depth);
            return Some(format!("(new TBox({name}, {items}))"));
        }
        // The types of another family are that family's own to write.
        if matches!(ty, Ty::Added(_)) && ty != A_BOX && ty != Ty::Added(&BOXES) {
            return None;
        }
        let other = match program.draw.pick(6) {
            0 | 1 => None,
            2 | 3 => mapped(program, ty, depth),
            4 => self.read(program, ty, depth),
            _ => loose(program, ty, depth),
        };
        Some(other.unwrap_or_else(|| self.field(program, ty, depth)))
    }
}
