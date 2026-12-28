---
id: editor
title: "The editor: nvs lsp, nvs lsp-test, nvs dap and the VS Code extension"
summary: the language server — every request it answers, the diagnostics it publishes, the positions it speaks and the secrets it conceals — `nvs lsp-test`, the suite that freezes an editor answer as text, `nvs dap`, the debug adapter and its launch configuration, and the VS Code extension that is the reference client
keywords: nvs lsp, language server, @param, @return, @throws, doc comment tags, rename, signature help, find references, LSP, Language Server Protocol, editor, IDE, VS Code, stdio, initialize, hover, go to definition, completion, autocomplete, semantic tokens, syntax highlighting, document symbol, outline, selection range, folding, document link, code action, quick fix, refactor, convert to html template, fill route paths, routePath, publishDiagnostics, nvs/redactions, secret, position encoding, utf-8, utf-16, nvs lsp-test, .lspt, --coverage, extension, vsix, TextMate grammar, nvs.path, nvs.lsp.enable, nvs.secrets.redact, nvs.taint.mark, reveal secret, restart language server, activation, nvs dap, debugger, debug adapter, DAP, Debug Adapter Protocol, launch.json, breakpoint, conditional breakpoint, hit count, logpoint, step over, step into, step out, exception breakpoints, skipFiles, pathMappings, stopOnEntry, nvsCommand
---

# nvs lsp

    nvs lsp

The language server. Your editor starts it, not you. It reads Language Server Protocol 3.17
messages on standard input and writes them on standard output. If you run it in a terminal, it
prints nothing and seems to hang. No other part of `nvs lsp` writes to standard output. Any other
line there would be read as a protocol message, and the session would end.

It takes no arguments. The editor sends every setting in the `initialize` request. The editor owns
these settings, so a flag here would be a second copy that could be out of date.

One server works with every editor, and it has no code for one editor alone. An editor's extension
starts the process, sends the requests and shows the results. So every editor gets what this
section describes.

## What it answers

At `initialize`, the server lists the requests below as the ones it supports. A client sends only
these requests.

| Request | What the server returns |
|---|---|
| `textDocument/publishDiagnostics` | every diagnostic for the open document, filtered as the section *Diagnostics, and the phase gate* below describes. This is a notification. The server sends it when a document opens and after every edit. When the document closes, it sends one more with no diagnostics |
| `textDocument/hover` | the `///` comment above the declaration of the name, as Markdown. For a `Core` method, the hover shows its reference card. If there is neither, it shows the declared type of the value under the cursor. Inside the prefix of an `autoload` line, the hover shows the namespace it maps. It also lists, in order, the folders where a class of that namespace is looked for, and says which folder does not exist. A `{..}` part of the prefix shows the folder name it replaces. Inside the string of `'App\User' as class<Model>`, the hover is the same as for the class name `App\User`. The same is true for a class name you pass to `Core\Reflect::forClass` or `Core\Test::assertThrows`. Inside a path you pass to a function that reads or writes a file, such as `Core\IO::read('data/x.json')`, the hover shows the full path. It also says whether a file or a folder is there. Inside the name you pass to `Core\Config::set` or `Core\Config::restore`, the hover says how a request may change that setting |
| `textDocument/definition` | the place where the name is declared, in any file that the `require` lines load. The type checker finds the declaration, and the server uses its result. So an imported name goes to the same place the compiler uses. Inside the string of `'App\User' as class<Model>`, it is the declaration of the class the string names. The string must be the whole class name. `use` lines and the current namespace do not apply, the same as when the program runs |
| `textDocument/completion` | the methods of a value whose class is known, and the static methods and constants of a class name. After `Type::`, the list has the cases of an enum. Where nothing is written before the cursor, the list has the keywords that are allowed there and the variables in scope. A row looks like the declaration. A method is `name(params)` with the return type on the right, a constant is `NAME = value`, and a class shows its namespace in brackets. When you accept a method, the editor writes its parentheses and opens signature help. Inside the path of a `require` or of an `autoload` line, the list has folders and files. They are the folders and `.nvs` files in the folder the path names so far. The path is relative to the file you are editing. An `autoload` path offers folders only. The list opens when you type the opening quote or a `/`. When you accept a folder, it opens again for the next part of the path. Inside the prefix of an `autoload` line, the list has the namespaces your code declares. Inside the string of `'App\User' as class<Model>`, the list has the classes your program declares that are a `Model`. Inside a class name you pass to `Core\Reflect::forClass`, the list has every class your program declares. For `Core\Test::assertThrows`, it has the error classes. These lists give whole names, such as `App\Blog`. Inside a path you pass to a function that reads or writes a file, the list has the files and folders of that folder. The path is relative to the file you are editing. This works for a `Core` function such as `Core\IO::read`, and for your own function whose parameter has `#[Core\Path]`. A path that starts at a root, such as `/srv/data/`, lists that folder. Inside the name you pass to `Core\Config::set` or `Core\Config::restore`, the list has the settings a request may change. It gives one part of the name at a time, such as `limits` and then `memory` |
| `completionItem/resolve` | the description of the one row the editor shows. It is the reference card of a `Core` method, the line of a class or enum, or the `///` comment above your own declaration. The server reads it only when the editor needs it, so the list stays small. In VS Code, press Ctrl+Space a second time while the list is open to show this description. It stays open after that |
| `textDocument/semanticTokens/full` | what each name in the document is, such as a class, a method or a variable. The editor uses it for colours that a regular expression cannot choose |
| `textDocument/semanticTokens/range` | the colour data of `semanticTokens/full`, for the lines the editor shows |
| `textDocument/semanticTokens/full/delta` | the colour data of `semanticTokens/full`, as the changes since the server's last colour answer for that document |
| `textDocument/documentSymbol` | the outline of the entry file: every declaration in it, as a tree |
| `textDocument/selectionRange` | the syntax nodes around the cursor, innermost first. Expand selection uses it to select the next larger node |
| `textDocument/foldingRange` | every construct that is three lines or longer, and the comment blocks |
| `textDocument/documentLink` | a link for each `require` path, to the file it loads. A link for each path of an `autoload` line, to the folder it names. A glob links to the folder before its `*`. A root that does not exist has no link. The prefix of an `autoload` line links to the first of its folders that exists. A path you pass to a function that reads or writes a file links to that file or folder, if it exists. In VS Code, Ctrl+click on a folder link shows that folder in the Explorer |
| `textDocument/codeAction` | the quick fixes, the refactor and the source actions below |
| `nvs/redactions` | the byte ranges the editor must hide. This request is Novis's own, because the protocol has no request for it |

Every quick fix comes from the diagnostic that reported the problem. Examples are the rename that
corrects the case of an identifier, and the rewrite of an old cast to `expr as T`. The server
offers no fix that the compiler would have to work out separately. The fixes are `quickfix`
actions. They are also grouped under `source.fixAll.nvs`, so an editor can run them on save.

One action is not a fix: **Convert to html template**, of kind `refactor.rewrite.htmlTemplate`. Put
the cursor on a string, or select it, and the action rewrites the string as an
``html`…` `` template that prints the same text:

```nvs
var $name = 'Ada';
echo "<p class=\"note\">Hello, $name</p>";
echo html`<p class="note">Hello, $name</p>`;
```

On an operand of a `.` chain, the action converts the whole chain. A variable, or a property or
array read on one, becomes a `{$…}` hole. Any other value becomes a `<?= … ?>` hole:

```nvs
var $name = "Ada";
echo "<b>" . $name . "</b> is " . Core\Str::upper("here") . '!';
echo html`<b>{$name}</b> is <?= Core\Str::upper('here') ?>!`;
```

The action changes what the line prints. Text from a plain string is escaped when it is printed,
and the text of an html template is printed as markup. So the action is never applied on save. Read
the preview before you apply it. It is offered for a double-quoted or single-quoted string. It is
not offered for a heredoc or nowdoc, for an array key, a `case` or `match` condition, a constant, or
the path of a `require` or `use`.

**Order class members** is a source action, of kind `source.orderMembers.nvs`. It sorts the
declarations of every class and interface in the file into one order. Types come first, then
constants, then properties, then methods. In each group, `static` declarations come before the
others. Then `public` comes before `protected`, and `protected` before `private`. The constructor is
the first method after the `static` methods. Declarations that are equal in this order keep the
order you wrote them in.

A declaration moves with its comments and its attributes. Enum cases and constructor parameters do not
move. The file is formatted as `nvs fmt` formats it. The action is offered when you ask for it, and
never on save. If the action changes the JSON key order of a class with `#[Core\Json\Derive]`, you see
the change in the edit. A class with `#[Core\Json\KeepKeyOrder]` keeps its properties in the order you
wrote them.

**Fill every missing route path in this file** is a source action, of kind
`source.fillRoutePaths.nvs`. It writes a `path` into every `#[Core\Route]` in the file that has none.
A route with no `path` has error `E0747`, and each path is the one that error's quick fix offers. The
path comes from the `routePath` option of the `autoload` line for the file's folder. Without that
option, it is
`/{class}/{method}/{params}`. A route that has a path does not change. `nvs code fill-paths` makes the
same change in many files at once.

When you rename a class or a method, or move a class to another folder, a route path can change too.
This happens when the path is the folder's `routePath` pattern filled with the old name. The path
changes to the pattern filled with the new name. The same edit adds
`#[Core\Route\Moved(from: '<old path>')]` above the route, so the old URL gets a `308` to the new one.
A path that does not follow the pattern does not change. If nobody used the old URL, delete the
`#[Core\Route\Moved]` line.

## Doc comment tags

A doc comment can describe a method's parameters with `@param`, its return value with `@return`
and its errors with `@throws`. The editor uses these tags in the following places:

- **Completion.** After `@` in a doc comment, the list has the tags that the declaration below can
  take. A property gets no `@param`, and a `void` method gets no `@return`. After `@param `, the list
  has the parameters that have no `@param` yet, in the order of the signature. After `@throws `, the
  list has the classes that extend `Throwable`.
- **Hover and signature help.** Hover over a method shows its description, then each parameter,
  the return value and the errors. Hover over a parameter inside the method shows its `@param`
  sentence. Signature help shows the sentence of the parameter you are typing.
- **Rename.** Rename a method's parameter, and the editor also changes its `@param` line and the
  `name:` of every call that passes it by name. You can start the rename on the parameter or on the
  `$name` of its `@param` line. If the editor cannot read one of the calls, it does not rename. The
  parameter of a constructor and of an anonymous function cannot be renamed.
- **References.** Find references, highlight and go to definition treat the `$name` of an `@param`
  line as a use of the parameter.
- **Quick fixes.** A tag with a type gets a fix that deletes the type. An `@param` for a parameter
  that no longer exists gets a fix that renames it to the one undocumented parameter. When a comment
  has an `@param` for some parameters, a new parameter gets a fix that adds its empty `@param` line.

## Diagnostics, and the phase gate

The editor shows what `nvs check` reports, with one filter. **When a file does not parse, the
editor shows only the parse error.** Name resolution and the type check read the syntax tree. When
the file does not parse, their errors are about code that nobody wrote. While you type, a file is
often incomplete. So the errors of those phases are not shown for that file until it parses again.

The filter uses the error code. `E00xx` (the lexer) and `E01xx` (the parser) are the phases that
build the tree. An error from either hides `E03xx` (name resolution) and `E04xx`, `E07xx` and
`E08xx` (the type check) for the same file. This filter is the phase gate. The server still runs
every phase on the whole file. It does not change any diagnostic. It only leaves some of them out.

The server publishes diagnostics for open documents. When a file changes, every document that
requires it is checked again. So when you fix a class in one file, the error goes away in the file
that uses the class.

## Positions, encodings and document sync

Novis counts a position in bytes from the start of the file. LSP gives a position as a line number
and a character number in that line. The protocol allows
two encodings for the character, and the client and the server choose one at `initialize`. **The
server takes `utf-8` when the client offers it.** A client that offers nothing gets `utf-16`, the
protocol's default. The server converts each column to the encoding of that client. So a line with
characters of several bytes gives the same place in both encodings.

The editor sends only the changed part of the document after each change. The server keeps a copy of
each open document and changes that copy. It then parses the whole document again, which takes a few milliseconds for
one file.

When you type while the server works on a request, the server stops that request. It returns the
protocol's error `ContentModified`, and the editor sends the request again if it still needs the
answer. When the editor cancels a request with `$/cancelRequest`, the server stops it in the same
way and returns the error `RequestCancelled`. When you edit a file while the server checks it, the
server stops that check. It then checks the newest text of the file.

## Semantic tokens

The colours come from two layers, and this is the second. A TextMate grammar in the editor colours
what a regular expression can find: a keyword, a string, a type. The server colours what only the
parser can tell. Where the server would have to guess, it gives no colour.

This is the legend the server declares. The order is part of the protocol's encoding:

```text
namespace  class  interface  enum  enumMember  type
method  property  parameter  variable  typeParameter
```

It has three modifiers. `defaultLibrary` is on every `Core` class, so you can see which code is the
standard library. `tainted` is on every use of a value from outside the program, such as request
data. `secret` is on every use of a password or a key. These two modifiers are Novis's own, so an
editor needs its own colour for them. The other names come from the protocol, and every theme
already has colours for them.

## Concealed secrets

`nvs/redactions` takes a document and returns a list of ranges, each with its kind. The editor must
hide each `secretLiteral` range. Such a range is a value written in the code that is assigned to a
`secret` variable. When a string assigned to such a variable inserts a value, the inserted part is
hidden too.

A `taintedDeclaration` range is the name of a declaration whose type is `tainted`. The editor never
hides it. It shows a symbol next to it. The server sends these ranges only when the setting
`nvs.taint.mark` is not `off`, and `off` is the default. A password on a shared screen is a
security problem. A tainted value on a shared screen is not, so the symbol only helps you learn.

The server chooses both kinds of range. The client does not. A client that hid every variable named
`password` would have a second and weaker definition of a secret.

A value is hidden only when it is assigned to a `secret` variable. What the value looks like does
not matter. A value written in the code has no type qualifier such as `secret`. So the server
checks the variable that each such value in the file is assigned to.

Semantic tokens with a modifier are not used for this. A client that does not know a modifier shows
the plain token. Here, that would make the secret visible.

## Call hierarchy

Call hierarchy shows the methods that call a method, and the methods it calls. Put the cursor on a
method's name or on a call to it, and ask your editor for its call hierarchy. Each entry lists the
places where the call is written. A test that sends a request with `Core\Test::request` counts as a
caller of the route's handler. This works when the method and the path are written as literal values.

Some calls are not shown. A call through a `callable` value is not shown. A call on a `mixed` value is
not shown either. The editor cannot know which method such a call runs.

## The routes and tests that use a method

Above a method, a lens shows how many routes and tests use it, for example `used by 2 routes, 3 tests`.
Click the lens to run those tests. In VS Code, the results appear in the Test Results view.

After you run a program's tests with **Run with Coverage**, the test count comes from that run. It
counts the tests that ran a line of the method. Until then, the count is read from the code, and the
lens shows `(static)`. A count that starts with `at least` may be too low. A call through a
`callable` value or a `mixed` value may also reach the method.

## The grants of a route's program

Hover a `#[Route]` attribute, or the name of the method it is on, to see the program's grants. The
first line names the `nvs.toml` file that the grants come from. Each grant has one line with its
scope, for example the folders `fs.read` allows or the hosts `net.connect` allows. A grant that the
file does not write shows its default, followed by `(default)`.

The grants belong to the whole program. Every route of the program has the same grants. The editor
reads `nvs.toml` again for each hover, so the next hover shows a change to the file. If there is no
`nvs.toml`, the hover says so and lists the default policy.

## Restricted classes and methods

A `[[restrict]]` table in `package.toml` says where a class or method may be used. The editor shows
this in four places:

- A use in a place the table does not allow is an error, `E0664`. The message says where the use is
  allowed. The error links to the line of `package.toml` that has the rule.
- If the rule has a `replace` value, the quick fix for the error writes that code in place of the use.
- Hover a restricted class or method to see where it is allowed, the rule's note, and the file and
  line of the rule.
- In the completion list, a method you cannot use at the cursor is at the end of the list. Its
  details say where it is allowed.

The editor checks your open files again when a `package.toml` changes. This includes the
`package.toml` of every package your program loads.

## Where a tainted or secret value came from

Hover a value whose type is `tainted` or `secret` to see where that came from. A `tainted` value comes
from outside the program, such as request data. A `secret` value is a password or a key. The hover
lists each step with its line. The first step is where the value entered the method: a call that
returns it, a value of type `mixed`, or a declared parameter. The next steps are each assignment,
each `.` and each string that inserts the value.

If a call removes `tainted` or `secret`, the hover shows that call in bold. An example is
`Core\Html::escape`. You can also hover an argument of a call, to see the path of the value that the
call receives. The path covers one method only. A parameter declared `tainted string` is where the
value entered that method.

## What a recorded request ran at a query

With `[debug] store` on, `nvs serve` records each request, and `nvs debug` keeps the records. Above
each `Core\Db` call that sends a statement, a lens then shows what the newest recorded request ran
there. An example is `1000 queries, 102.3 ms in total, slowest 2.4 ms, one statement repeated 1000
times`. A statement that repeats is often a query inside a loop. One query for the whole list is
usually much faster.

Click the lens to open that request in the debug viewer. The lens shows only records of the text
you see. After you edit the file, the lens appears again when a request runs the new text. The editor
reads the records and changes nothing in them.

## What it does not answer

The server has no formatter. `nvs fmt` formats a file. It also has no go to declaration. Novis has
no separate declarations, so go to definition finds the one place where a name is written.

# nvs lsp-test

    nvs lsp-test <paths>... [--coverage]

The editor-behaviour suite. Each case is a document, a cursor, a request and the answer frozen as
text; the paths are case files, or directories walked for `*.lspt`. It prints `N passed, M failed`
and exits non-zero if any case failed.

It is a different suite from `nvs test`, and shares no summary with it: one number that meant both
"the language does what it says" and "the editor answers what it should" would mean neither.

## What a case looks like

```text
--TEST--
a `Core`-owned enum answers its cases off its name alone
--FILE--
<?nvs
var $o = Core\Arr::Order::<|>
if (true) {
--REQUEST--
completion
--EXPECT--
Asc     enumMember 0
Desc    enumMember 1
```

- `--TEST--` is one line saying what the case pins.
- `--FILE--` is the document. `--FILE <relative/path>--` writes another file beside it, which is
  how a case reaches across a `require`.
- `<|>` is the cursor: exactly one, removed before the document is analysed, and none at all for a
  request that needs none.
- `--REQUEST--` is one line — the request's name, then any `key=value` arguments.
- `--EXPECT--` is the answer, exact and byte for byte.

**The document usually does not parse, and that is the point.** The unclosed brace in the case
above is what a real buffer looks like halfway through a keystroke, and a suite that only ever
asked about valid code would not be testing the thing the editor is for.

## The requests a case may ask

`diagnostics`, `hover`, `definition`, `completion`, `semanticTokens`, `documentSymbol`,
`selectionRange`, `foldingRange`, `documentLink`, `codeAction`, `redactions`. These arguments exist:

| Argument | On | What it does |
|---|---|---|
| `phase=all` | `diagnostics` | switches the phase gate off, so the case sees everything the walk reported |
| `changed=` | `diagnostics` | writes the case's `--FILE <path>.changed--` over the file `<path>` after the first answer. The answer is then the diagnostics the editor shows once it checks the file again |
| `prefix=` | `completion` | narrows the list to the labels starting with it, as typing would |
| `limit=` | `completion` | keeps the first N entries of a list already sorted by label |
| `types=` | `semanticTokens` | narrows the answer to those token types |

## How an answer is written down

The rendering is the server's own, so no case invents a spelling and no expectation depends on
where a walk happened to visit first. A diagnostic is `L:C-L:C severity CODE message` sorted by
position; a definition is `file:L:C`, naming the file as the case wrote it; a completion is its
label, kind and detail in three columns, sorted by label; a semantic token is `L:C+length type
modifiers`; a fold is `L-L kind`; an outline is one indented line per symbol; a hover is its
Markdown verbatim. An answer with nothing in it is `none`. A diagnostic's link to another file is
the line `related file:L:C message` under it. A completion item that sorts after every other is
written after them, with the line `sorted last: detail` under it.

Positions are 1-based here, in both columns — a case is read by people.

```text
--TEST--
a file whose parse failed publishes the parse error and not the cascade under it
--FILE--
<?nvs
var $broken = ;
var $other = $nope;
--REQUEST--
diagnostics
--EXPECT--
2:15-2:15 error E0102 expected an expression
```

## Coverage

    nvs lsp-test --coverage tests/lsp/

prints the request × construct matrix instead of the summary line: which kinds of syntax each
request has actually been asked about. Coverage is read off the node each case's question landed
on and is never declared by the case, so the matrix is a reading of the corpus rather than a list
somebody maintains — and a case added to a directory counts the moment it is written, with nothing
to register.

# nvs dap

    nvs dap

The debug adapter. An editor starts it, and a person does not. It reads Debug Adapter Protocol
messages on standard input and writes them on standard output. It takes no arguments. Everything
about the program arrives in the editor's `launch` request.

`nvs dap` runs the program inside its own process. What the program writes to standard output and
standard error appears in the editor's debug console as text. The program cannot write a protocol
message, even if it prints one. Its standard input is empty.

`nvs dap` only starts programs. It cannot attach to a program that is already running, and nothing
in Novis listens for a debugger. A production server cannot be debugged.

## The launch configuration

In VS Code, you write this in `.vscode/launch.json`, or start it from the Run and Debug view:

```json
{
  "type": "nvs",
  "request": "launch",
  "name": "Run file",
  "mode": "run",
  "program": "${file}"
}
```

| Field | What it does |
|---|---|
| `mode` | `run` runs the program, as `nvs run` does. `test` runs its `#[Test]` methods, as `nvs test` does. `serve` starts a server, as `nvs serve` does. The default is `run` |
| `program` | The `.nvs` file. This field is required |
| `args` | The arguments the program gets. Under `serve`, `--listen <address>` or `--port <port>` sets where the server listens. Without them, `[server] listen` applies. Any other argument under `serve` is an error |
| `cwd` | The folder the program runs in |
| `env` | Environment variables for the program. A `null` value removes the variable. `LISTEN_PID`, `LISTEN_FDS` and `LISTEN_FDNAMES` are ignored here |
| `stopOnEntry` | `true` stops the program at its first statement |
| `filter` | Under `test`, only the tests whose name contains this text run |
| `skipFiles` | Glob patterns, such as `"**/vendor/**"`. A step does not stop in a file that matches. Under *All Exceptions*, an exception that such a file catches does not stop the program |
| `pathMappings` | Pairs of folders, each `{ "localRoot": "<folder in the editor>", "remoteRoot": "<folder the program reads>" }`. Use it when the program reads its files from another folder, such as in a container |
| `nvsCommand` | The `nvs` binary VS Code starts for this session. It can also be a command line as a list, such as `["docker", "exec", "-i", "app", "nvs"]`. VS Code adds `dap` at the end. Empty means the binary the rest of the extension uses |

Under `test`, the tests run one at a time. A stop shows the test that is running.

Under `serve`, the server always runs in `development` mode. This is true whatever `[mode] default`
says. A breakpoint stops the request that reaches it. The server answers other requests while that
request is stopped. The `listening on` line appears in the debug console, so `--port 0` works too.

With `pathMappings`, each path that starts with a `localRoot` is changed to start with its
`remoteRoot` before `nvs dap` uses it. This is true for `program`, `cwd` and each breakpoint. Each
path in the Call Stack view is changed back. The longest root that matches is used. `skipFiles`
patterns are matched against the editor's path.

## What you can do while debugging

- **Breakpoints**, with a condition, a hit count or a log message. The next section explains each.
- **Step over, step into and step out.** A step stops at the next statement. A step into a `Core`
  method steps over it. A step over an `await` stops at the next statement of the same function,
  and other tasks run while it waits.
- **The returned value.** After a step out, the Variables view shows the value the function
  returned, first, as `f() returned`. If the function has no return type written, the value is
  shown redacted, because it may be `secret`.
- **Pause.** A pause stops the program at its next statement.
- **Exceptions.** *Uncaught Exceptions* is on by default. It stops where an exception is thrown that
  no `catch` handles. *All Exceptions* stops at every `throw`. Each exception stops the program once.
- **Threads.** Each task of the program is a thread in the Call Stack view. When one task stops,
  every task of the same request stops.
- **The task tree.** While the program is stopped, the *Novis Tasks* view in Run and Debug shows
  each task under the task that started it. A task that waits for its child tasks is shown as
  `waiting`. Select a stopped task to open its file at the line where it stopped. The view gets
  its data from the custom request `nvsTaskTree`. `nvs dap` reports `supportsNvsTaskTree` when it
  starts.

A `secret` value is shown redacted in the Variables view.

## Conditions, hit counts and log messages

A condition is an expression over the variables of the function where the breakpoint is. It may read
variables, properties and array elements. It may use literals, operators and comparisons. Its type
must be `bool`. It may not call a function or a method, assign a value, or `await`. So a breakpoint
never changes what the program does.

    $count > 3 && $user->name == 'admin'

That condition is valid. `count($items) > 3` is not valid, because it calls a function. A condition
that is not valid leaves its breakpoint unverified, and the editor shows the error on it. A
condition may not read a `secret` variable.

If a condition cannot be evaluated when the program reaches it, the program stops there. The debug
console says why.

A hit count is `N`, `>N`, `>=N`, `==N` or `%N`. `N` alone means `>=N`. A hit is counted only when the
condition is true.

A log message writes a line to the debug console, and the program does not stop. A part in `{}` is
an expression, with the same rules as a condition. It may read a `secret` variable, and shows it
redacted:

    total is {$total} for {$user->name}

# The VS Code extension

    editors/vscode

The reference client, and what a person installs to write Novis in VS Code. It colours a `.nvs` file
the moment the file opens, starts `nvs lsp` behind it, and shows what that server answers. You
install it from the VS Code Marketplace, where its id is `novis-lang.nvs`. VSCodium, Cursor and other
VS Code builds install it from Open VSX, with the same id. Each release also has it as a `.vsix` file.

It holds no knowledge of the language. Every diagnostic, completion, hover, definition and semantic
colour it shows arrived over the protocol from the server described above; its own source starts a
process, reads settings and draws. A second answer to what a name means — one written here, in
TypeScript, beside the compiler's — would be a thing to keep in step forever and would be the wrong
one first.

## What it claims

`.nvs`, and nothing else. It starts when you open a Novis document, when the workspace has a file
named `nvs.toml`, or when you start a debug session of type `nvs`. It also starts when you open a
`vscode://novis-lang.nvs/` link, such as a profile link in the debug viewer. In any other window it
does not start.

It adds breakpoints to `.nvs` files and a debugger of type `nvs`. A debug session starts
`nvs dap`, described above, with the same binary the language server uses, or with the launch
configuration's `nvsCommand`. VS Code offers a configuration for each `mode` when you add one to
`launch.json`.

A file named `nvs.toml` gets completion and nothing else. After a `[`, you get the block headers. On an
empty line under a header, you get the keys of that block, with the default and the comment from the
default file. A key the block already sets is not offered again. The extension does not claim TOML
files, so a TOML extension you already have still colours and checks the file. The editor shows both
extensions' completions together.

A second language is registered for `.nvst` and `.lspt` — the two case formats above — coloured and
nothing more, so a case reads as the program inside it. No server is started for one.

## Colour arrives twice

A TextMate grammar ships in the extension and colours what a regular expression can see: keywords,
strings, comments, type positions, the `<?nvs ?>` and `<?= ?>` openers and the HTML around them. That
is what makes a file legible before any process has started. Semantic tokens from the server land on
top once it answers, correcting the places only a parse can decide — which of two identically spelled
names is a class, which is a parameter, which value carries `secret`.

Both layers ship *names*, never colours. Every scope is a standard TextMate name suffixed `.nvs`,
every token type is one of LSP's own, and the extension changes no colour unless you ask it to.
Your theme keeps its opinions about what a keyword looks like. The two
modifiers Novis adds are not in LSP's legend and cannot be, so a theme that has never heard of
`tainted` styles the token underneath it — the value is coloured as the variable it is, rather than
as nothing.

The extension turns on semantic highlighting for `.nvs` files. Some themes turn it off, and then the
editor ignores every token the server sends. Your theme still picks each colour. To turn it off, set
`"editor.semanticHighlighting.enabled": false` inside `"[nvs]"` in your settings.

Some themes give class names and methods almost the same colour. You can fix that in two ways. The
extension has two colour themes, **Novis Dark** and **Novis Light**, and you can pick one. Or you can
turn on `nvs.highlighting.distinctNames`, which keeps your theme and adds two colours for these names.

### Change a Novis colour

VS Code's `editor.tokenColorCustomizations` setting changes the colour of a token, also for one theme
only. This setting changes the colour of `///` doc comments in Novis Dark:

```json
"editor.tokenColorCustomizations": {
  "[Novis Dark]": {
    "textMateRules": [
      { "scope": "comment.line.documentation", "settings": { "foreground": "#7A9E86" } }
    ]
  }
}
```

Use `editor.semanticTokenColorCustomizations` and `workbench.colorCustomizations` the same way.

## The settings it contributes

| Setting | Default | What it does |
|---|---|---|
| `nvs.path` | `""` | absolute path to the `nvs` binary. Empty, or a path where there is no file, means look it up on `PATH` |
| `nvs.lsp.enable` | `true` | whether to run the server at all. Off leaves the TextMate colour and nothing else |
| `nvs.lsp.trace.server` | `"off"` | log the frames exchanged with the server into the Novis output channel — `off`, `messages`, or `verbose` for the frame bodies too |
| `nvs.check.scope` | `"workspace"` | which files the server reads, so which types completion offers and which files diagnostics are published for — `workspace` for every file under the workspace folder, which is also the only scope an unreferenced private member is dimmed at, `open` for the open documents and what they require or autoload |
| `nvs.codeLens.enable` | `true` | whether a declaration carries its reference, implementor and override counts as a lens. Click a lens to see the list of places it counts |
| `nvs.inlayHints.parameterNames` | `true` | whether a literal argument shows the name of the parameter it fills, such as `length:` before `4`. With `false`, only the type hints after a `var` stay |
| `nvs.template.services` | `true` | whether the editor's own HTML, CSS and JavaScript services answer inside an inline-HTML region |
| `nvs.template.format` | `true` | whether the editor's own HTML formatter lays out the markup of a template after `nvs fmt` has laid out the Novis — see below |
| `nvs.secrets.redact` | `true` | conceal the ranges the server reports as `secret` |
| `nvs.taint.mark` | `"off"` | whether a `tainted` value carries a marker glyph as well as the token modifier every theme already styles — `off`, `declaration` for each declaration whose type carries it, or `sink` |
| `nvs.ast.enable` | `false` | whether the Explorer shows the **Novis AST** panel, and the command palette shows **Novis: Show AST** |
| `nvs.lsp.debounce` | `150` | how many milliseconds the server waits after a keystroke before it checks the file again. `0` checks after every keystroke |
| `nvs.highlighting.distinctNames` | `false` | gives class names and methods two different colours in `.nvs` files, and keeps your colour theme. On adds colour rules for the current theme to `editor.semanticTokenColorCustomizations` in your user settings. Off removes the rules you did not change |
| `nvs.stubs.dir` | `""` | the directory the server writes the `Core` declaration files to, which Go to Definition on a `Core` name opens. Empty is a directory inside the extension's own storage, one per server version. A server that gets no directory from its editor writes to the `lsp` folder in the data folder |
| `nvs.debugViewer.openIn` | `"editor"` | where the debug viewer button opens the viewer. `editor` opens it in a panel of the editor, and `browser` opens it in your web browser |

Changing `nvs.path` or `nvs.lsp.enable` restarts the server, since neither can reach one that is
already running.

The rest divide by who reads them. `nvs.secrets.redact`, `nvs.taint.mark`, `nvs.template.services`,
`nvs.template.format`, `nvs.ast.enable`, `nvs.highlighting.distinctNames` and `nvs.debugViewer.openIn` are the client's own and take effect on the next redraw, request, save or click,
and `nvs.lsp.trace.server` is read by the LSP client library off the id the server is started under.

`nvs.check.scope`, `nvs.codeLens.enable`, `nvs.inlayHints.parameterNames` and `nvs.lsp.debounce` are
read by the server. When you change one, the client sends the new values to the running server, and
they apply at once. A new `nvs.check.scope` makes the server read the files of the new scope again. A
new `nvs.inlayHints.parameterNames` makes the editor ask for its hints again. `nvs.stubs.dir` applies
the next time the server starts, which **Novis: Restart Language Server** does.

## The commands it contributes

Every one is under the **Novis** category in the command palette.

| Command | Title | What it does |
|---|---|---|
| `nvs.restartServer` | Restart Language Server | stops the server and starts it again, which is also what clicking the status item does |
| `nvs.revealSecret` | Reveal Secret | uncovers the one concealed range under the cursor, in this window |
| `nvs.hideSecrets` | Hide Secrets | conceals every range revealed in this window again |
| `nvs.convertToHtmlTemplate` | Convert to html template | applies the server's **Convert to html template** action at the cursor. It is also in the editor's context menu |
| `nvs.checkWorkspace` | Check Workspace | indexes every `.nvs` file in the workspace once, and says how many files the index holds. `nvs.check.scope` keeps its value |
| `nvs.run` | Run File | starts the `nvs` task that checks the open file, then compiles and runs it |
| `nvs.test` | Run Tests | starts the `nvs` task that runs the open file's `#[Test]` methods, or the `.nvst` cases under it |
| `nvs.showAst` | Show AST | shows the open file's syntax tree, from `nvs ast --json`, in the editor's tree view. The panel and this command are off until you turn on `nvs.ast.enable` |
| `nvs.viewProfile` | View Profile | opens a speedscope profile, such as one from `nvs run --profile=speedscope`, in a viewer inside the editor. The profile stays on your computer |
| `nvs.useNovisTheme` | Use Novis Colour Theme | switches to **Novis Dark** or **Novis Light**, the one that matches your current theme's light or dark kind |
| `nvs.downloadBinary` | Download nvs | installs the newest `nvs` release this extension can talk to. See below |
| `nvs.openReleases` | Open Releases | opens the release page in the browser |
| `nvs.openDebugViewer` | Open Debug Viewer | opens the debug viewer of `nvs debug` where `nvs.debugViewer.openIn` says. It is the pulse button in the title bar of a `.nvs` file, a `.nvst` file and `nvs.toml` |
| `nvs.openDebugViewerInBrowser` | Open Debug Viewer in Browser | opens the debug viewer in your web browser |

## Which binary answered, and which it refuses

The status item on a Novis document names the server: starting, the version that is answering, or
why nothing is. It is the editor's own language-status surface rather than a bar item of Novis's
making, so it sits where every other language's does.

The client refuses a server outside its own `major.minor` series. It learns the version at
`initialize`, because that is where a language server reports one and there is nowhere earlier to
read it from; a binary from another series is stopped there and is never handed a document, a
request or the editor's attention. The extension and `nvs` ship from one commit, so the versions
agree unless a `nvs.path` points somewhere else on purpose.

The client looks for `nvs` in three places, in this order, and uses the first one that starts and
passes the version check:

1. the file `nvs.path` names;
2. `nvs` on `PATH`;
3. the copy **Novis: Download nvs** installed.

When the server is answering, the status item says which of the three it came from.

## Installing nvs from the editor

The extension does not include `nvs`. When none of the three places has one that answers, the status
item says so, and clicking it starts the download. A message offers the same two commands:

- **Novis: Download nvs** finds the newest release with the same `major.minor` version as the
  extension, and downloads the archive for this machine. It skips a release that GitHub marks as a
  pre-release. It checks the archive against the
  release's `SHA256SUMS` file before it unpacks anything. If the check fails, it keeps nothing and
  names the file that failed. The binary goes into the extension's own storage, and the server
  restarts on it.
- **Novis: Open Releases** opens the release page. Use it to download `nvs` yourself, for example
  to verify the archive with `gh attestation verify`.

Nothing is downloaded unless you run one of these commands. There is no check for updates. The
installed copy is always the last of the three places, and it is never written into `nvs.path`. An
`nvs` you install yourself later is used before it.

## Concealed values, on this side of the wire

`nvs/redactions` decides the ranges; this client draws them. A `secretLiteral` range is blurred in
place — a decoration and not an edit, so the buffer is still the file on disk byte for byte and the
cursor, the selection and every edit address the real text.

There are three ways to uncover one range, and they differ in what they leave behind. Hovering it
offers a **Reveal** link, and `nvs.revealSecret` does the same at the cursor; both stay uncovered
until the editor closes or `nvs.hideSecrets` runs. **Putting the cursor inside a range also
uncovers it, for exactly as long as the cursor is there** — moving out covers it again, and nothing
records that it was open. Each way uncovers the one range: a second secret on the same line stays
covered, the reveal is this window's and not the file's, and nothing is written down, so closing the
editor ends it.

The extension asks the server for these ranges with one `nvs/redactions` request per document at a
time. When you type before the answer arrives, the extension sends one more request with the newest
text after that answer.

### What the concealment does not reach

The blur is cosmetic, and this list is part of the decision rather than a caveat on it — a redaction
trusted past its reach is worse than none.

- **Workspace search results and quick-open previews** render matching lines outside any editor, so
  no decoration applies to them.
- **Diff and version-control views** can be decorated, but there is no type information for the
  "before" side, so the old value of an edited secret is visible in the review of that edit.
- **The minimap** renders from the buffer.
- **Any other extension's** hover, lens or webview reads the document text directly.
- **A copy of a concealed range copies the plaintext.** Nothing may intercept the clipboard.
- **The file itself** is on disk, in the working tree, and in the history the moment it is
  committed. Concealing a hardcoded credential does not make it less hardcoded.

The blur is also a weaker concealment than an opaque fill would be: the smear is a convolution, so a
recording of the screen carries more of the value than a fill would, and a short, low-entropy secret
keeps its shape.

A `taintedDeclaration` range is the opposite instruction and is never concealed — it is a name to
mark, and only where `nvs.taint.mark` asks. The client conceals any range kind it does not recognise
rather than showing it, so a server that grows a third kind cannot leak one through an older client.

## Inside a template

The half of a `.nvs` file that is markup is answered by the editor's own HTML service rather than by
Novis. The boundaries are the server's — `nvs/regions` reports every run of inline HTML, and a
`<?= … ?>` hole splits the markup around it into two runs rather than one span covering it — and the
client forwards completion, hover, the colour picker and the linked ranges that rename a tag into
them. Outside a region nothing is forwarded and Novis answers, which includes the first byte of the
`<?` that closes one.

`nvs.template.services` is `false` to turn all of it off, for a project with its own HTML tooling.

**Formatting is `nvs fmt` first, then the editor's HTML formatter over the markup.** A format request
runs `nvs fmt` over the whole buffer, asks `nvs/regions` where the markup in what it answered is, and
hands the editor's own HTML formatter each chunk: the markup between a `?>` that ends its line and the
`<?nvs` that reopens code, `<?= … ?>` holes included. A chunk's lines start at the indentation of its
`?>` line — which `nvs fmt` has put at the depth of the block it sits in — so markup nests from the
code around it, and the line holding the closing `<?nvs` starts there too. Nesting inside a chunk is
the HTML formatter's, in `nvs fmt`'s four-space unit whatever the editor's `tabSize` says, so a chunk
and the code around it agree on what a level is. A hole's bytes are Novis's and are never edited: a
chunk whose layout would move one is left exactly as written, and `nvs fmt --check` passes over every
file this pass formatted. `nvs.template.format` is `false` to leave the markup alone, and then a
format request is `nvs fmt` and nothing else.

Novis has exactly one formatter of its own either way: the embedded services are not registered as
formatters and the server declares no formatting provider. Two things the HTML service does for an
`.html` file do not reach a region: Emmet abbreviation expansion, and HTML validation.

## What it does not do

No language logic, which is the rule the whole client is shaped by: no parser, no formatter and no
table of what a construct means. What it may depend on is an allowlist, and a test enforces the list
rather than a reviewer.

No UI of its own where the editor already has one. Server health is the language-status item.
Coverage uses VS Code's own Testing API. A profile opens in a viewer that reads the open format.
The debugger is VS Code's own debug view over `nvs dap`. The *Novis Tasks* view is a VS Code tree
view that shows what `nvs dap` returns. None of them is a panel Novis builds and maintains.

