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
``html`…` `` template with the same text:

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

A `taintedDeclaration` range is the name of a variable whose type is `tainted`: its value comes from
outside the program. The editor never hides it. It shows a symbol after the name when the setting
`nvs.taint.mark` is not `off`. The default is `off`. The server sends these ranges with every value
of the setting. A password on a shared screen is a security problem. A tainted value on a shared
screen is not, so the symbol only helps you learn.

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
no separate declarations, so go to definition finds the one place where a name is declared.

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
standard error appears in the editor's debug console as text. This is also true for output that
looks like a protocol message. The editor never reads the program's output as a message. The
program's standard input is empty.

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
  returned, first, as `f() returned`. If the function has no return type written, the view hides the
  value, because it may be `secret`.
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

A `secret` value is a password, a key or another value that must not be shown. The Variables view
hides such a value.

## Conditions, hit counts and log messages

A condition is an expression over the variables of the function where the breakpoint is. It may read
variables, properties and array elements. It may use literals, operators and comparisons. Its type
must be `bool`. It may not call a function or a method, assign a value, or `await`. So a breakpoint
never changes what the program does.

    $count > 3 && $user->name == 'admin'

That condition is valid. `count($items) > 3` is not valid, because it calls a function. When a
condition is not valid, the program does not stop at that breakpoint. The editor shows the breakpoint
as unverified, with the error. A condition may not read a `secret` variable.

If a condition cannot be evaluated when the program reaches it, the program stops there. The debug
console says why.

A hit count is `N`, `>N`, `>=N`, `==N` or `%N`. `N` alone means `>=N`. A hit is counted only when the
condition is true.

A log message writes a line to the debug console, and the program does not stop. A part in `{}` is
an expression, with the same rules as a condition. It may read a `secret` variable, but the line
does not show the value:

    total is {$total} for {$user->name}

# The VS Code extension

The extension adds Novis to VS Code. It colours a `.nvs` file when you open it. Then it starts the
language server `nvs lsp` and shows what the server returns. The language server is a program that
reads your code and finds errors, completions and declarations.

You install the extension from the VS Code Marketplace, where its id is `novis-lang.nvs`. VSCodium,
Cursor and other VS Code builds install it from Open VSX, with the same id. Each release also has it
as a `.vsix` file.

For Novis code, every error, completion, hover text and definition comes from the server. So the editor and
`nvs check` use the same type checker.

## What it claims

The extension handles `.nvs` files. It starts in each of these cases:

- You open a `.nvs`, `.nvst` or `.lspt` file.
- The workspace has a file named `nvs.toml`.
- You start a debug session of type `nvs`.
- You open a `vscode://novis-lang.nvs/` link, such as a profile link in the debug viewer.

In any other window it does not start. It also does not start in a workspace that you have not
trusted, because a workspace can choose which `nvs` program runs.

It adds breakpoints to `.nvs` files and a debugger of type `nvs`. A debug session starts `nvs dap`
with the same `nvs` program that the language server uses. The launch configuration can name another
one in `nvsCommand`. Its `mode` is `run`, `test` or `serve`. VS Code offers a configuration for each
`mode` when you add one to `launch.json`.

In a file named `nvs.toml`, you get completion. After a `[`, the list has the names of the blocks. On
an empty line in a block, it has the keys of that block, each with its default and a description. A
key that the block already sets is not in the list. The extension does not register the TOML
language. A TOML extension that you already have still colours and checks the file, and you see the
completions of both.

A `.nvst` file is a test case of the Novis language. A `.lspt` file is a test case of the language
server. In these files, the extension adds colours, and no errors or completion.

In the file list of the Explorer, a letter beside a file shows what the file declares. `C` is one
class, `I` an interface, `E` an enum and `T` a type alias. `R` is a file with routes.

## Colour arrives twice

The colours of a `.nvs` file come in two steps:

1. When the file opens, a grammar in the extension colours keywords, strings, comments, types and
   the HTML. This needs no server.
2. When the server answers, it corrects the colours that need a full parse. For example, it knows
   whether a name is a class or a parameter. These corrections are called semantic highlighting.

Your theme chooses every colour. The extension only tells the theme what each word is. The server
adds two marks that other languages do not have. `tainted` is a value from outside the program, such
as request data. `secret` is a value that must not be shown, such as a password. A theme with no
style for them shows the usual colour of a variable.

The extension turns on semantic highlighting for `.nvs` files, also when your theme turns it off. To
use only the first step, set `"editor.semanticHighlighting.enabled": false` inside `"[nvs]"` in your
settings.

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
| `nvs.path` | `""` | the full path of the `nvs` program. When it is empty, or no file is at this path, the extension uses `nvs` from `PATH` |
| `nvs.lsp.enable` | `true` | runs the language server. With `false`, a file has only its basic colours, and **secret values are not hidden** |
| `nvs.lsp.trace.server` | `"off"` | writes the messages between the editor and the server to the Novis output channel. `messages` writes one line for each message, and `verbose` also writes its content |
| `nvs.check.scope` | `"workspace"` | which files the server reads. Completion, references and errors cover these files. `workspace` is every file in the workspace folder. `open` is the open files and the files they load with `require` or `autoload`. Only with `workspace`, a private method or property that nothing uses is shown in a paler colour |
| `nvs.codeLens.enable` | `true` | shows a line above a declaration with the number of its references, implementations and overrides. Click the line to see the list of places |
| `nvs.inlayHints.parameterNames` | `true` | whether a literal argument shows the name of the parameter it fills, such as `length:` before `4`. With `false`, only the type hints after a `var` stay |
| `nvs.template.services` | `true` | uses the editor's own HTML, CSS and JavaScript support in the HTML of a `.nvs` file |
| `nvs.template.format` | `true` | formats the HTML of a `.nvs` file with the editor's HTML formatter, after `nvs fmt` has formatted the Novis code |
| `nvs.secrets.redact` | `true` | blurs each value in the code that is assigned to a `secret` variable |
| `nvs.taint.mark` | `"off"` | with `declaration`, shows the symbol `◆` after the name of each local variable whose type is `tainted`. In this version, `sink` does the same as `declaration` |
| `nvs.ast.enable` | `false` | whether the Explorer shows the **Novis AST** panel, and the command palette shows **Novis: Show AST** |
| `nvs.lsp.debounce` | `150` | how many milliseconds the server waits after a keystroke before it checks the file again. `0` checks after every keystroke |
| `nvs.highlighting.distinctNames` | `false` | gives class names and methods two different colours in `.nvs` files, and keeps your colour theme. On adds colour rules for the current theme to `editor.semanticTokenColorCustomizations` in your user settings. Off removes the rules you did not change |
| `nvs.stubs.dir` | `""` | the folder for the files that show the declarations of `Core`. Go to Definition on a `Core` name opens one of them. Empty means a folder in the extension's own storage, one for each server version |
| `nvs.debugViewer.openIn` | `"editor"` | where the debug viewer button opens the viewer. `editor` opens it in a panel of the editor, and `browser` opens it in your web browser |

A change to `nvs.path` or `nvs.lsp.enable` restarts the server. A change to `nvs.stubs.dir` needs a
restart that you do yourself, with **Novis: Restart Language Server**. Every other setting applies
without a restart. After a change to `nvs.check.scope`, the server reads the files again.

## The commands it contributes

Every one is under the **Novis** category in the command palette.

| Command | Title | What it does |
|---|---|---|
| `nvs.restartServer` | Restart Language Server | stops the server and starts it again |
| `nvs.revealSecret` | Reveal Secret | shows the one hidden value under the cursor, in this window |
| `nvs.hideSecrets` | Hide Secrets | hides every value again that you revealed in this window |
| `nvs.convertToHtmlTemplate` | Convert to html template | applies the server's **Convert to html template** action at the cursor. It is also in the editor's context menu |
| `nvs.checkWorkspace` | Check Workspace | reads every `.nvs` file in the workspace once, and says how many files it read. `nvs.check.scope` keeps its value |
| `nvs.run` | Run File | starts the `nvs` task that checks the open file, then compiles and runs it |
| `nvs.test` | Run Tests | starts the `nvs` task that runs the open file's `#[Test]` methods, or the `.nvst` cases under it |
| `nvs.showAst` | Show AST | shows the open file's syntax tree, from `nvs ast --json`, in the editor's tree view. The panel and this command are off until you turn on `nvs.ast.enable` |
| `nvs.viewProfile` | View Profile | opens a speedscope profile, such as one from `nvs run --profile=speedscope`, in a viewer inside the editor. The profile stays on your computer |
| `nvs.useNovisTheme` | Use Novis Colour Theme | switches to **Novis Dark** or **Novis Light**, the one that matches your current theme's light or dark kind |
| `nvs.downloadBinary` | Download nvs | installs the newest `nvs` release that works with this extension |
| `nvs.openReleases` | Open Releases | opens the release page in the browser |
| `nvs.openDebugViewer` | Open Debug Viewer | opens the debug viewer of `nvs debug` where `nvs.debugViewer.openIn` says. It is the pulse button in the title bar of a `.nvs` file, a `.nvst` file and `nvs.toml`, and **Debug** in the status bar |
| `nvs.openDebugViewerInBrowser` | Open Debug Viewer in Browser | opens the debug viewer in your web browser |

## Which binary answered, and which it refuses

While a `.nvs` file is open, the `{}` in the status bar of VS Code has an entry for Novis. The entry
shows that the server is starting, or its version, or why no server runs. Click it to restart the
server. When the extension found no `nvs` that works, a click downloads one.

The extension and the server must have the same `major.minor` version. For example, extension `0.4.2`
works with every `nvs` `0.4.x`. The extension stops a server with another version before it sends any
of your code to it.

The extension looks for `nvs` in three places, in this order:

1. the file that `nvs.path` names;
2. `nvs` on `PATH`;
3. the copy that **Novis: Download nvs** installed.

It uses the first place that has a file. If that program does not start, or has the wrong version, the
extension tries only the third place. So an old `nvs` in `nvs.path` hides a newer one on `PATH`. The
entry says which of the three places the running server came from.

The extension runs a copy of the file. So you can replace `nvs` while the editor is open, and the
server then restarts with the new version.

## Installing nvs from the editor

The extension does not include `nvs`. When it finds no `nvs` that works, it shows a message with two
buttons. They run these commands:

- **Novis: Download nvs** finds the newest release with the same `major.minor` version as the
  extension, and downloads the archive for this machine. It skips a release that GitHub marks as a
  pre-release. Before it unpacks the archive, it checks it against the release's `SHA256SUMS` file. If
  the check fails, it keeps nothing and names the file that failed. The program goes into the
  extension's own storage, and the server restarts with it.
- **Novis: Open Releases** opens the release page. Use it to download `nvs` yourself, for example
  to verify the archive with `gh attestation verify`.

Nothing is downloaded until you choose it. There is no check for updates. The
downloaded copy is always the last of the three places, and the extension never writes its path into
`nvs.path`. An `nvs` you install yourself later is used before it.

## Secret values are blurred

The editor blurs each value in the code that is assigned to a `secret` variable. The server decides
which values these are. The name of the variable does not matter. The blur changes only what you see.
The text of the file stays the same.

There are three ways to see one value:

- Put the cursor inside it. The blur returns when you move the cursor out.
- Hover it and click **Reveal**.
- Put the cursor in it and run **Novis: Reveal Secret**.

After **Reveal**, the value stays visible until you close the file or run **Novis: Hide Secrets**. An
edit that moves the value to another place in the file also hides it again. Each way shows one value
only, and only in this window. Nothing is saved, so the value is hidden again when you open the file
the next time.

### What the concealment does not reach

The blur protects against a person who looks at your screen. It does not protect the text itself. The
real value is still visible or readable in these places:

- **Before the server answers.** A file that you open shows its values until the first answer. When no
  server runs, for example with `nvs.lsp.enable = false`, a file you open is never blurred. A blur that
  is already there stays when the server stops.
- **After a failed request.** When the server fails twice to say which values are secret, the Novis
  entry in the status bar shows `secrets shown` and names the file.
- **Other files.** Only a `.nvs` file on disk is blurred. A new file that you have not saved is not,
  and neither is a `.nvst` file, a `.env` file or `nvs.toml`.
- **Other variables.** A password that is assigned to a variable without `secret` is not blurred.
- **Search results and the Quick Open preview.** They show the matching lines outside the editor.
- **Diff and source control views.** The old value of a secret that you changed is visible there.
- **The minimap.** It draws the text of the file.
- **Other extensions.** They can read the text of the file, and show it in their own hovers and views.
- **The clipboard.** When you copy a hidden value, the clipboard gets the real value.
- **The file itself.** The value is in the file on disk and in every commit that has the file.

A blur is also weaker than a solid block of colour. In a recording of your screen, a person may be able
to work out a short or simple value from its shape.

So do not write a real password in your code. Read it from the environment or from a secret file.

## Inside a template

A `.nvs` file can contain HTML outside the `<?nvs ?>` code. In that HTML, the editor's own HTML support
gives you completion, hover texts and the colour picker. With VS Code's linked editing on, a change
to an opening tag also changes its closing tag. Inside `<?nvs ?>` and `<?= ?>`, the answers come from
Novis.

Set `nvs.template.services` to `false` to turn off the HTML support, for example when you use another
HTML extension. Emmet abbreviations and the check for HTML errors do not work in a `.nvs` file.

**Format Document** formats a `.nvs` file in two steps:

1. `nvs fmt` formats the whole file. A file with a syntax error is not changed.
2. The editor's HTML formatter formats each block of HTML. A block starts at the beginning of
   the file or after a `?>` at the end of a line. It ends at the next `<?nvs`.

Each block of HTML starts at the indentation of its `?>` line. The HTML inside is indented by four
spaces for each level, as in `nvs fmt`, also when `tabSize` has another value. The code in a
`<?= ... ?>` never changes. If the HTML formatter would change it, the block keeps the layout from
`nvs fmt`. A file formatted this way also passes `nvs fmt --check`.

Set `nvs.template.format` to `false` to run only `nvs fmt`.

## What it does not do

The extension has no parser, type checker or formatter for Novis. `nvs` does that work, so another
editor can use the same server.

It uses the parts that VS Code already has where it can. Test coverage appears in the Testing view.
Debugging uses the Run and Debug view, and the *Novis Tasks* view there shows the tasks of a stopped
program. The **Novis AST** panel is an ordinary tree view. Only a profile and the debug viewer open in
panels of their own.
