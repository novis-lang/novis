A `secret` value may not become output, a log line, a dump or a `Throwable` message
(`rule:security/secret-sinks-refuse`), and the toolchain is held to the bar it enforces on everyone
else: no command this project ships prints one in the clear. The diagnostic record already carries
the redaction as a node kind, which is what makes plaintext, JSON and HTML renderings agree from one
place (`rule:errors/record-transformations`).

The AST dump carries **no literal text**: a literal node has its span, so a reader holding the file
already has the text, and a reader without the file is never handed a `secret` literal's bytes
(`crates/nvs-syntax/src/walk.rs`, `rule:ide/ast-json-schema-is-frozen`). The dump needs no placeholder,
because the parse that writes it cannot know which literal is `secret` and so prints none of them.

A compiler diagnostic's source snippet prints a `secret` literal **masked**: one `*` per character
between its quotes, so the caret under a later argument still points at it. Which literals are
`secret` is the checker's answer, from the walk the editor's redaction ranges come from
(`crates/nvs-types/src/redaction.rs`), so the terminal and the editor conceal the same bytes. The
compile path hands those ranges to the source map, and the diagnostic's record takes its snippet
line from there (`crates/nvs-diagnostics/src/record.rs`), so the text and `nvs check --json` both
inherit it. A suggestion whose edit touches a concealed literal is left out of the record, because
its replacement could quote it; `nvs check --fix` still applies it. A file that does not parse has
no checker answer, so a snippet under a syntax error is printed as written.

`nvs meta --json <entry>` masks the same literals in a default, a signature and a constant's value, and
so do the completion row of a constant and the hover that lists a value's path. Each reads the source
through `SourceFile::shown_text` or `SourceFile::masked`.

A debugger shows the value a function returned redacted when its resolved return type contains a
`secret` at any depth: behind an alias, in an array or in a field of a shape
(`may_return_secret` in `crates/nvs-ir/src/lower/mod.rs`).

**The compile cache has a `secret` literal as it is written.** A compiled program needs its constants,
and the source file beside it has the same text. So the cache is guarded as a file and not masked: each
folder it creates is private to the account that runs `nvs` (`publish` in `crates/nvs-cli/src/cache.rs`,
`create_private_root` in `crates/nvs-config/src/data.rs`). No command prints an entry.

The mask keeps the literal's length visible. That is the trade an editor's decoration already makes
(`rule:ide/redaction-covers-bytes-only`), and it buys a caret that stays under the code it names.

This rule is about what the toolchain **prints**, and it is enforced by the compiler for every caller.
What an editor draws over a buffer it did not print is a separate mechanism in a separate chapter
(`rule:ide/redaction-ranges-come-from-the-server`), and neither one covers for the other: the
dump holds no literal with no editor running, and no decoration anywhere puts a value back into a
rendering this rule has already redacted.

**Declined:**
- **Encrypting the compile cache.** The key would be a file of the same account, so whoever reads the
  cache reads the key too, and every warm start would pay for the decryption.
- **`[redacted]` in place of the literal.** It hides the length, and it moves every character after
  it on the line, so a caret drawn from the record's columns lands under the wrong code.
