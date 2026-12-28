`Core\Ast::parse` calls directly into the same lexer and parser the compiler itself runs, so a
construct that parses when a file is compiled parses identically when a running program parses the
same text, and a rejected construct is rejected identically in both places. There is no second
grammar implementation anywhere in the project.

**Parsing a file is that one member composed with `Core\IO::read`, and there is no `parseFile`.** A
path is the filesystem's question, so asking it through a second member would put a `fs.read` check
somewhere other than the door that already owns one (`rule:security/capability-check-at-the-door`),
and leave the class holding a capability for the sake of one spelling. Two calls keep `Core\Ast`
capability-free, which is what `rule:security/reflection-needs-no-capability` rests on.

The return value is a **typed** node tree — one class per production, named for the production the
grammar's own walk names — never an untyped array or a stringly-keyed structure. Handing back the
parse tree as untyped data would be exactly the shortcut `token_get_all()` takes, reintroduced at the
one place a fully-typed alternative is easiest to give. Those classes are identity rather than
surface: none carries a registry row, so no source can name one in a type position, and a node's
production is what `Core\Reflect::forObject` answers and `kind()` is the same production spelled
short.

**A node says where it is and never what it says.** `line()`, `column()` and `offset()` name the
first character of the production — the line and column counted from 1, the column in characters and
the offset in bytes — so a `#[Test]` that walks the tree reports a `file:line` rather than only a
verdict, and a structural rule becomes a report rather than a check. No member answers a node's own
source text: the position is derived from the argument rather than carried out of it, which is what
keeps `parse`'s `$source` qualifier-neutral, and a caller wanting the text holds the string it passed
and slices it at the offset itself.

**A parsed tree is inert. There is no path from an AST value back into execution.** `eval` does not
exist and stays rejected: a string has no stable identity, no cache key, and no capability-grantable
path. A program can walk a tree, print it, or rewrite it into a new source string to hand to a human
or a file — never a way to run what it describes. Shipping this is therefore not `eval` under a
different name; it is the same refusal restated.

A handler that passes request text to `parse` makes the parser reachable by whoever sent the
request, so its bounds hold at run time as they do at compile time: nesting past 96 levels stops the
parse with an error, and once it stops, the rest of the input costs at most one step per token. A type
declared in a class body, a link of a chain and a `tainted` or `secret` each count as a level. A chain
gives its levels back when it ends, so the parser also counts the height of the tree. A link that makes a
tree of more than 512 levels stops the parse with the same error. Without that, 18 KB of chains around
chains made a tree that overflowed the parse's stack and ended the process. The
parse ends soon after its first error that no trial can undo, and keeps that error alone. It reads
`memory`, `cpu_time` and `wall_time` before each statement and once per 1,024 tokens. The parse, the
walk and the shaping run on a stack of their own of 8 MiB, because the tree may nest several hundred
levels deep and the program may have used most of its own stack. The
same seed corpus the parser's fuzz target reads is replayed through `Core\Ast::parse`, and a fuzz
target of its own drives the member with arbitrary input.

**Memory:** one object per node of the parsed source, plus one array per node with children,
charged to the request that called `parse` and freed with the tree. The source's line table is held
only for the length of the call. The parse asks the memory limit before its lists grow. At each question
the parser keeps room for twice what it has taken and for eight copies of the source, because a list may
double and an error may quote a long word. So some sources need about twice the memory that the call
reaches. The tree is walked once more to count its nodes, so the walk asks for its whole size at once and
keeps no other room.

The stack of the parse is reserved for the length of the call, and only the pages it touches are
committed. Nothing waits during the call, so a core has at most one.

**Declined:**
- **A check of the program's own stack at each level.** The drop of the parser's tree recurses too and
  can check nothing, and the same text would then parse or fail by how deep its caller is.
- **An untyped array for the tree.** That is the `mixed`-shaped shortcut `rule:types/declaration`
  closes everywhere else.
