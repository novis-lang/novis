//! The CSS selector subset `Core\Xml\Node::find` and `::findAll` read, and the
//! one walk those two and `::textContent` make over a subtree:
//! `rule:core-classes/a-node-finds-elements-by-a-selector`.
//!
//! # The grammar
//!
//! A *part* is a tag name (`h2`), `*`, `#id`, `.class`, `[name]` or
//! `[name=value]`, with the value bare or in quotes. A *step* is one or more
//! parts with no space between them, and a tag name or `*` comes first. White
//! space between two steps is the descendant combinator, and `>` is the child
//! combinator. Nothing else is read.
//!
//! **Every selector this accepts is valid CSS with the same meaning.** That is
//! why a name may not start with a digit, and why a backslash is refused
//! rather than read as itself: each is something CSS reads another way. A form
//! added later then changes no selector that is already written.
//!
//! # What a match costs
//!
//! [`matches`] goes down the tree once and never back up. Each open element
//! carries two sets: the steps its ancestors reached and the steps its parent
//! reached, one bit per step. So a node costs at most one test per part,
//! whatever the combinators are, where a matcher that looks back up from each
//! node would cost the depth to the power of the steps. [`PARTS_CEILING`] is
//! what lets a set be one word.
//!
//! # Memory
//!
//! Per call: the parsed selector, whose names are slices of its text, and one
//! [`Open`] for each element the walk is inside. A parse bounds that depth, so
//! both are small, and both are freed when the member returns.

use std::ops::ControlFlow;

use nvs_runtime::{DeadlineBatch, Fault, NvsArray, ObjHeader, Value};

use super::{ATTRIBUTES_SLOT, CHILDREN_SLOT, Kind, NAME_SLOT, NODE, kind_of, wrong_slot};
use crate::format::Written;

/// The parts one selector may have. A set of steps is a `u64`, and a step has
/// at least one part. It also bounds the work between two reads of the
/// deadline, which the walk counts by node.
const PARTS_CEILING: usize = 64;

/// Why a selector was refused, and where.
#[derive(Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The bytes of the selector the message is about.
    pub written: Written,
    /// What is wrong, as a sentence with no period at its end.
    pub message: String,
}

impl Refusal {
    /// The sentence a call throws: the message, and the character it is about.
    pub(super) fn thrown(&self, text: &str) -> String {
        let before = text.get(..self.written.at).unwrap_or(text);
        format!(
            "the selector is not valid at character {}: {}",
            before.chars().count() + 1,
            self.message
        )
    }
}

/// One test an element passes or fails.
#[derive(Debug, PartialEq, Eq)]
enum Part<'a> {
    /// `*`.
    Any,
    /// `h2`: the element's name, exactly as the tree has it.
    Name(&'a str),
    /// `.note`: one token of the `class` attribute.
    Class(&'a str),
    /// `[name]`.
    Has(&'a str),
    /// `[name=value]`, and `#id` as `[id=value]`, which is what it means.
    Equals(&'a str, &'a str),
}

/// The parts one element must pass, and how it hangs under the step before.
#[derive(Debug, PartialEq, Eq)]
struct Step<'a> {
    /// Whether `>` stands before this step. Never set on the first one.
    child: bool,
    parts: Vec<Part<'a>>,
}

/// A selector that parsed: at least one step and at most [`PARTS_CEILING`].
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Selector<'a> {
    steps: Vec<Step<'a>>,
}

/// Whether `text` is a selector, for a literal the checker reads.
///
/// # Errors
///
/// [`parse`]'s, so a literal refused while checking is exactly one the call
/// would have thrown for (`rule:expressions/preparation-preserves-behaviour`).
pub fn validate(text: &str) -> Result<(), Refusal> {
    parse(text).map(drop)
}

/// `text` as a [`Selector`].
///
/// # Errors
///
/// A [`Refusal`] for anything outside the module's § *The grammar*.
pub(super) fn parse(text: &str) -> Result<Selector<'_>, Refusal> {
    let mut reader = Reader { text, at: 0 };
    let mut steps = Vec::new();
    let mut count = 0usize;
    let mut child = false;
    reader.skip_space();
    if reader.peek().is_none() {
        return Err(reader.refused("the selector is empty"));
    }
    loop {
        let mut parts = Vec::new();
        while let Some(ch) = reader.peek() {
            if is_space(ch) || ch == '>' {
                break;
            }
            let from = reader.at;
            parts.push(reader.part(parts.is_empty())?);
            count += 1;
            if count > PARTS_CEILING {
                return Err(Refusal {
                    written: Written {
                        at: from,
                        len: reader.at - from,
                    },
                    message: format!("a selector may have at most {PARTS_CEILING} parts"),
                });
            }
        }
        if parts.is_empty() {
            return Err(reader.refused(if child {
                "an element must follow `>`"
            } else {
                "an element must come before `>`"
            }));
        }
        steps.push(Step { child, parts });
        reader.skip_space();
        child = reader.take('>');
        if child {
            reader.skip_space();
        } else if reader.peek().is_none() {
            return Ok(Selector { steps });
        }
    }
}

/// CSS's white space, which is ASCII only.
fn is_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{c}')
}

/// Whether CSS lets a name contain `ch` without an escape.
fn is_name_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') || !ch.is_ascii()
}

/// A position in a selector's text.
struct Reader<'a> {
    text: &'a str,
    /// A byte offset, always at a character's start.
    at: usize,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn take(&mut self, wanted: char) -> bool {
        let found = self.peek() == Some(wanted);
        if found {
            self.at += wanted.len_utf8();
        }
        found
    }

    fn skip_space(&mut self) {
        let rest = &self.text[self.at..];
        self.at += rest.len() - rest.trim_start_matches(is_space).len();
    }

    /// `message`, about the next character, or about the end of the text.
    fn refused(&self, message: impl Into<String>) -> Refusal {
        Refusal {
            written: Written {
                at: self.at,
                len: self.peek().map_or(0, char::len_utf8),
            },
            message: message.into(),
        }
    }

    /// The next part. `first` is whether it opens its step, which is the only
    /// place a tag name or `*` may stand.
    fn part(&mut self, first: bool) -> Result<Part<'a>, Refusal> {
        if self.take('#') {
            return Ok(Part::Equals("id", self.name("an id")?));
        }
        if self.take('.') {
            return Ok(Part::Class(self.name("a class name")?));
        }
        if self.take('[') {
            return self.attribute();
        }
        let Some(ch) = self.peek() else {
            return Err(self.refused("the selector ends too early"));
        };
        if ch == '*' || is_name_char(ch) {
            if !first {
                return Err(self.refused("a tag name or `*` must come first, as in `h2.note`"));
            }
            return if self.take('*') {
                Ok(Part::Any)
            } else {
                Ok(Part::Name(self.name("a tag name")?))
            };
        }
        Err(self.refused(match ch {
            ':' => "`:` is not supported, so a pseudo-class such as `:first-child` is not allowed"
                .to_owned(),
            ',' => "a list with `,` is not supported. Make one call for each selector".to_owned(),
            '+' | '~' => format!("`{ch}` is not supported. Only a space and `>` join two elements"),
            // Only a control character is escaped, because it does not print.
            _ if ch.is_control() => format!("`{}` is not allowed here", ch.escape_default()),
            _ => format!("`{ch}` is not allowed here"),
        }))
    }

    /// The rest of `[name]` or `[name=value]`, after its `[`.
    fn attribute(&mut self) -> Result<Part<'a>, Refusal> {
        self.skip_space();
        let name = self.name("an attribute name")?;
        self.skip_space();
        if self.take(']') {
            return Ok(Part::Has(name));
        }
        if !self.take('=') {
            return Err(self.refused("`=` or `]` must follow the attribute name"));
        }
        self.skip_space();
        let value = match self.peek() {
            Some(quote @ ('"' | '\'')) => self.quoted(quote)?,
            _ => self.name("a value without quotes")?,
        };
        self.skip_space();
        if !self.take(']') {
            return Err(self.refused("`]` must follow the attribute value"));
        }
        Ok(Part::Equals(name, value))
    }

    /// A value between two `quote`s.
    fn quoted(&mut self, quote: char) -> Result<&'a str, Refusal> {
        let opening = self.refused("this quote is never closed");
        self.take(quote);
        let from = self.at;
        while let Some(ch) = self.peek() {
            if ch == quote {
                let value = &self.text[from..self.at];
                self.take(quote);
                return Ok(value);
            }
            if matches!(ch, '\\' | '\n' | '\r' | '\u{c}') {
                return Err(self.refused("a value cannot contain a backslash or a line break"));
            }
            self.at += ch.len_utf8();
        }
        Err(opening)
    }

    /// A name CSS reads without an escape. `what` says which name is wanted.
    fn name(&mut self, what: &str) -> Result<&'a str, Refusal> {
        let rest = &self.text[self.at..];
        let len = rest.find(|ch| !is_name_char(ch)).unwrap_or(rest.len());
        let name = &rest[..len];
        if name.is_empty() {
            return Err(self.refused(format!("{what} must come here")));
        }
        let unsigned = name.strip_prefix('-').unwrap_or(name);
        if unsigned.is_empty() || unsigned.starts_with(|ch: char| ch.is_ascii_digit()) {
            return Err(Refusal {
                written: Written { at: self.at, len },
                message: format!(
                    "{what} cannot start with a digit. Write the value in quotes, as in \
                     `[id=\"7\"]`"
                ),
            });
        }
        self.at += len;
        Ok(name)
    }
}

/// The steps an element may complete, one bit per step already reached above.
#[derive(Clone, Copy, Default)]
pub(super) struct Reached {
    /// Steps the parent element matched.
    parent: u64,
    /// Steps any element above matched, the parent included.
    above: u64,
}

impl Selector<'_> {
    /// Tests the element `receiver`, under elements that reached `under`.
    /// Returns whether it matches the whole selector, and what its own
    /// children stand under.
    ///
    /// # Errors
    ///
    /// A `Fault::fatal` for a slot the parse did not write.
    pub(super) fn matches(
        &self,
        receiver: *mut ObjHeader,
        under: Reached,
        member: &str,
    ) -> Result<(bool, Reached), Fault> {
        let mut own = 0u64;
        for (at, step) in self.steps.iter().enumerate() {
            let reached = if step.child {
                under.parent
            } else {
                under.above
            };
            if at > 0 && reached & (1 << (at - 1)) == 0 {
                continue;
            }
            if passes(receiver, &step.parts, member)? {
                own |= 1 << at;
            }
        }
        let whole = own & (1 << (self.steps.len() - 1)) != 0;
        Ok((
            whole,
            Reached {
                parent: own,
                above: under.above | own,
            },
        ))
    }
}

/// Whether the element `receiver` passes every one of `parts`.
fn passes(receiver: *mut ObjHeader, parts: &[Part<'_>], member: &str) -> Result<bool, Fault> {
    for part in parts {
        let passed = match *part {
            Part::Any => true,
            Part::Name(wanted) => {
                let held = crate::instance::slot(receiver, NAME_SLOT);
                let name = held
                    .as_text()
                    .ok_or_else(|| wrong_slot(&NODE, member, NAME_SLOT, held))?;
                name == wanted
            }
            Part::Class(wanted) => attribute(receiver, "class", member)?.is_some_and(|value| {
                value
                    .as_text()
                    .is_some_and(|text| text.split_ascii_whitespace().any(|token| token == wanted))
            }),
            Part::Has(name) => attribute(receiver, name, member)?.is_some(),
            Part::Equals(name, wanted) => attribute(receiver, name, member)?
                .is_some_and(|value| value.as_text() == Some(wanted)),
        };
        if !passed {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The value of one attribute of `receiver`, borrowed from the element.
fn attribute(receiver: *mut ObjHeader, name: &str, member: &str) -> Result<Option<Value>, Fault> {
    let held = crate::instance::slot(receiver, ATTRIBUTES_SLOT);
    let pairs = held
        .array_ptr()
        .ok_or_else(|| wrong_slot(&NODE, member, ATTRIBUTES_SLOT, held))?;
    Ok(crate::arr::borrowed(pairs).get(name.as_bytes()))
}

/// One element [`descend`] is inside: its children, and where it is in them.
struct Open<S> {
    children: std::mem::ManuallyDrop<NvsArray>,
    from: usize,
    /// What `visit` returned for this element.
    under: S,
}

impl<S> Open<S> {
    fn new(receiver: *mut ObjHeader, under: S, member: &str) -> Result<Self, Fault> {
        let held = crate::instance::slot(receiver, CHILDREN_SLOT);
        let children = held
            .array_ptr()
            .ok_or_else(|| wrong_slot(&NODE, member, CHILDREN_SLOT, held))?;
        Ok(Self {
            children: crate::arr::borrowed(children),
            from: 0,
            under,
        })
    }
}

/// Calls `visit` on every node under `node`, in document order. `node` itself
/// is not visited.
///
/// `visit` takes a node, its kind and what it returned for the node's parent,
/// which is `under` for the first level. What it returns goes to the node's own
/// children, and a break ends the walk.
///
/// **Iterative**: a tree may be about a thousand levels deep, and a native
/// frame per level would exhaust a task's stack.
///
/// The walk also ends where `deadline` found the deadline passed. The caller
/// then discards what it collected and reports it with
/// [`DeadlineBatch::finish`].
///
/// # Errors
///
/// A `Fault::fatal` for a value that is not a node or a slot the parse did not
/// write, and what `visit` returns.
pub(super) fn descend<S: Copy>(
    node: Value,
    under: S,
    member: &str,
    deadline: &mut DeadlineBatch,
    mut visit: impl FnMut(Value, *mut ObjHeader, Kind, S) -> Result<ControlFlow<(), S>, Fault>,
) -> Result<(), Fault> {
    let receiver = crate::instance::receiver(node, &NODE, member)?;
    let mut open = vec![Open::new(receiver, under, member)?];
    while let Some(innermost) = open.last_mut() {
        let Some(at) = innermost.children.next_slot(innermost.from) else {
            open.pop();
            continue;
        };
        innermost.from = at + 1;
        if deadline.stopped() {
            return Ok(());
        }
        let child = innermost
            .children
            .value_at(at)
            .expect("next_slot only names live entries");
        let receiver = crate::instance::receiver(child, &NODE, member)?;
        let kind = kind_of(receiver, member)?;
        match visit(child, receiver, kind, innermost.under)? {
            ControlFlow::Break(()) => return Ok(()),
            ControlFlow::Continue(under) => {
                if kind == Kind::Element {
                    open.push(Open::new(receiver, under, member)?);
                }
            }
        }
    }
    Ok(())
}
