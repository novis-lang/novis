---
id: agents
title: "Coding agents: nvs agent, and what nvs agent init installs"
summary: the four commands a coding agent reads the language through — `primer`, `index`, `find` and `show` — over the `Core` registry and the chapters of this reference, the `nvs check` loop that closes them, and `nvs agent init`, which writes an `AGENTS.md` stanza and what the coding agent you run needs beside it, naming these commands and `nvs code` for the project's own code, and states no language fact
keywords: nvs agent, nvs code, nvs agent primer, nvs agent changes, --since, CHANGELOG.md, changelog, what changed, upgrade, nvs agent index, nvs agent find, nvs agent show, nvs agent init, nvs agent hook, --agent, --all, --force, --check, --no-hooks, --json, hook, check hook, check on edit, PostToolUse, postToolUse, settings.json, .claude/settings.json, hooks.json, .cursor/hooks.json, JSON, fingerprint, coding agent, LLM, AI assistant, agent instructions, AGENTS.md, SKILL.md, .claude, Claude Code, skill, Cursor, Codex, OpenCode, GitHub Copilot, .instructions.md, adapter, pointer, stale documentation, hallucinated member, nvs check loop
---

<!-- primer -->
# nvs agent

    nvs agent index                one line per Core member, enum, exception and attribute,
                                   one per chapter of this reference and per heading in it,
                                   then one per configuration key, command, flag and error code
    nvs agent find <query>         the index lines whose symbol matches the query
    nvs agent show <symbol>        a member's card: signature, description, parameters, errors;
                                   a heading's section; a chapter's list of sections
    nvs agent changes --since <v>  what changed in each release after version <v>
    --json                         with index, find, show or changes: print the answer as one
                                   JSON document

These commands are how a coding agent reads about the language. Each one prints the data that
`nvs meta --json` prints, which describes every `Core` class and method. It also prints the chapters
of this reference that the binary contains. The commands write nothing to disk and cache nothing.
So the output always describes the version of Novis that is installed.

An index line opens with the symbol `show` resolves and continues with that member's signature:

```text
Core\IO::read(string $path): string  [fs.read]
Core\Json::decodeAs<T>(string $json, { maximumDepth?: uint }): T
Core\Arr::Order  enum {Asc, Desc}
RuntimeError  exception extends Throwable
programs  chapter: Programs, files and names
programs#autoload-find-a-class-by-its-namespace  section: `autoload`: find a class by its namespace
```

The symbol is the line up to its first `(`, `<` or space. You can pass it to `show` as it is.
`show` also accepts the symbol with a generic's `<T>` still on it. A name in brackets after a
signature is the capability the call needs. A capability is a permission that `nvs.toml` gives. A
line without brackets is a method that reaches nothing outside the program.

**A key, a command, a flag and an error code have lines too.** Each of these lines opens with the
kind of name it carries:

```text
config: [server] max_in_flight
command: nvs serve
flag: nvs serve --port
code: E0621  A `[[server.mount]]` block does not describe a valid mount.
```

The symbol is the rest of the line after `config: `, `command: ` or `flag: `, and the code alone
after `code: `. The text after a code is the first sentence of what `show` prints for it. A key is also found by its dotted name, as `server.max_in_flight`. `show` prints a
key's comment from the shipped `nvs.toml` and the key's own line, and for a command or a flag it
prints the text `--help` prints.

**A keyword is found by its heading.** The index lists what `Core` declares. `autoload`, `require`
and `match` are part of the syntax, so no method has their names. Instead, each heading of this
reference has a line. Its symbol is the chapter's name, a `#`, and the heading in lowercase with `-`
between its words. `show` prints that section. With a chapter's name alone, as in `show programs`,
it prints the chapter's summary and then the lines of its sections.

`find` compares the query with the symbol only, and ignores case. A query with a type name does not
return every method that returns that type. Use `find` instead of `grep` on the index. The shell
removes the backslash from a namespaced name before `grep` sees it. `grep` then finds nothing, and
that looks the same as a name the language does not have.

When a query matches nothing, `find` prints nothing on standard output and succeeds. The index is
complete. So no `Core` symbol, heading, key, command, flag or code contains that word. The language
can still have the feature, because a keyword can appear under a heading with another name. So
standard error says what was searched. It also points to the list of chapters at the end of
`nvs agent primer`.

`show` looks up one exact symbol. When it does not find the symbol, it exits with a non-zero status.
It then prints the nearest names that exist. For a section such as `testing#some-heading`, the
sections of that chapter with the most words in common with the heading come first.

**`--json` is for a tool that reads the answer.** With `--json`, `index`, `find` and `show` print
one JSON document with `schemaVersion: 1`. For `index` and `find`, `entries` is a list with one
record for each line. A record has the `symbol`, the `kind` and the `line`, and also `alias`,
`signature`, `capability`, `title` and `summary`. A key is `null` when the entry does not have that
part. The `kind` is `class`, `interface`, `member`, `enum`, `exception`, `attribute`, `chapter`,
`section`, `config`, `command`, `flag` or `code`. When nothing matches, `entries` is an empty list.

For `show`, the document is the record with the parts of the card added. A member has `prose`,
`params`, `returns` and `throws`. A class, an interface or an attribute has `prose` and `members`.
An enum has `prose` and `cases`. An exception has `parent` and `properties`, and a chapter has
`sections`.
A section, a key, a command, a flag and a code have `text`. An unknown symbol gives an `error` and a
`nearest` list of records, and the command exits with a non-zero status.

An agent works in four steps. It runs `find` with the name, runs `show` to print the card, writes
the program, and then runs `nvs check` on it. A diagnostic points at the line the program got wrong, so the check is part of
reading the language. A call to a function that does not exist is a common case. Every callable is
a method, and the help says where the built-in methods are:

```nvs error
<?nvs

array<int> $sizes = [3, 1, 2];
echo count($sizes), "\n";
```
```output
The built-in functions are in the `Core` namespace
```

`nvs agent find` with the name of the task is the next call.

# nvs agent primer

    nvs agent primer

`nvs agent primer` prints the one document a coding agent reads before it writes any code. It has
five parts:

- how to look things up with `nvs agent find` and `nvs agent show`;
- one complete program, with a note on each part of it;
- capabilities (the permissions a program needs, such as reading a file), with the smallest
  `nvs.toml` that allows a program to read a file;
- how `nvs reload` makes a running server use the code you changed;
- a list of the chapters of this reference.

The primer is printed on standard output. Like every other `nvs agent` command, it writes no file
and saves nothing.

Each part has a heading. These are the headings, in the order the primer prints them:

```text
# Novis, for a coding agent
## nvs agent
## A complete program, annotated
### Example 01: add up what a form sent
### Example 02: show the best scores first
### Example 03: answer a form with json
## `[capabilities]`
## nvs reload
## The chapters
```

The primer has no text of its own. Each part is a whole section of a chapter of this reference. The
`nvs` binary contains this reference, and the primer copies each section from it. The first line
gives the number of `Core` classes and methods, counted when you run the command. Because every
part comes from this binary, the primer always describes the language that this binary compiles.

# nvs agent changes

    nvs agent changes [--since <version>] [--json]

Prints what changed in Novis, from the changelog this binary contains. Each release has one
section, and the newest section is first. Read it before you edit a project that was written for
an older version of Novis.

- `--since 0.2.0` prints every release after `0.2.0`. A version older than the first release
  prints every section. A tag such as `v0.2.0` works too.
- Without `--since`, the command prints the section of the version this binary is. A build from
  source that is not a release has no section, so it prints nothing.
- A version newer than this binary prints nothing. A message on standard error names the version
  of this binary.
- A value that is not a version, such as `0.2`, is an error, and the exit status is `2`.

A section lists its changes under headings. *Breaking changes* is first, then *Features*,
*Fixes*, *Performance* and *Formatter*. A heading with no changes is not printed. *Formatter*
lists every change to what `nvs fmt` writes. After you read it, run `nvs fmt` once, and commit
the result on its own.

`--json` prints one document. It has `schemaVersion`, the `version` of this binary, the `since`
version or `null`, and a `sections` array. Each section has its `version`, its `date` and its
`text`, which is the section as the changelog has it.

```text
nvs agent changes --since 0.2.0
nvs agent changes --since v0.2.0 --json
```

The second command prints a document like this one:

```json
{
  "schemaVersion": 1,
  "sections": [
    { "date": "2026-11-02", "text": "### Features\n\n- ...", "version": "0.3.0" }
  ],
  "since": "0.2.0",
  "version": "0.3.0"
}
```

# nvs agent init

    nvs agent init [--agent <name>]... [--all] [--force | --check] [--no-hooks]

Writes the files that tell a coding agent these commands exist, into the project in the working
directory. It is the only command here that writes a file. Each file names the commands above. It
also names `nvs code`, which answers questions about your own project's code. It says nothing else.

Two kinds of file, and both say the same thing:

- **`AGENTS.md`** is read by most agent tools. `init` adds a stanza at the end of the file, between
  two comment markers. Your own text above and below the markers stays as it is. A project with no
  `AGENTS.md` gets a new one that has only the stanza.

      <!-- nvs agent: written by `nvs agent init`, fingerprint 1a2b3c4d -->

      ## Novis

      … the four commands, the nvs code commands, and the check loop …

      <!-- /nvs agent -->

- **An adapter**, for an agent that does not always read `AGENTS.md`. An adapter is the agent's own
  header over the same text the stanza has.

`init` installs for the coding agent that runs it. Each agent sets an environment variable in the
commands it runs, and `init` reads it:

| Agent | `--agent` | Found by | Gets beside `AGENTS.md` | Check hook |
|---|---|---|---|---|
| Claude Code | `claude-code` | `CLAUDE_CODE_CHILD_SESSION` | the skill `.claude/skills/novis/SKILL.md` | in `.claude/settings.json` |
| Cursor | `cursor` | `CURSOR_AGENT` | nothing | in `.cursor/hooks.json` |
| Codex | `codex` | `CODEX_THREAD_ID` | nothing | none |
| GitHub Copilot | `copilot` | `COPILOT_AGENT`, `AI_AGENT`, `COPILOT_AGENT_SESSION_ID` or `GITHUB_COPILOT_API_TOKEN` | the instructions file `.github/instructions/novis.instructions.md` | none |
| OpenCode | `opencode` | `OPENCODE` | nothing | none |

Claude Code reads `AGENTS.md` only in a project that has no `CLAUDE.md`, so it gets a skill. Copilot
does not say which of its tools read `AGENTS.md`, so it gets its own instructions file. The other
three read `AGENTS.md`.

**The check hook.** Claude Code and Cursor can run a command after each edit. `init` adds one entry
to that agent's settings file, and the agent then runs `nvs agent hook <agent>` after it edits a
file. For a `.nvs` file the command runs `nvs check` on it and shows the agent the errors. The other
three agents have no hook that runs a plain command, so they get none. This is the entry in
`.claude/settings.json`, under `hooks.PostToolUse`:

    {"matcher": "Write|Edit|MultiEdit", "hooks": [{"type": "command", "command": "nvs agent hook claude-code"}]}

This is the entry in `.cursor/hooks.json`, under `hooks.postToolUse`. A new file also gets
`"version": 1`:

    {"command": "nvs agent hook cursor", "matcher": "Write"}

`init` never touches `.claude/settings.local.json`. It adds the entry at the end of the list and
keeps every other key and entry in the order the file had them. The file is written back with
two-space indentation. `init` finds its entry by the command alone, so you can change the matcher.
A settings file that is not a JSON object, or whose `hooks` is not an object of lists, stops `init`
with an error before it writes any file. `--force` does not change that, because the file has your
other settings.

`--no-hooks` adds no hook, and removes the entry from each file that has it, for every agent. A file
that has nothing left but the empty frame `init` started it with is deleted. With `--check`,
`--no-hooks` means that hooks are not checked.

Cursor also runs the hooks in `.claude/settings.json`. When the project has Cursor's own hook too,
`nvs agent hook claude-code` prints nothing under Cursor, so the agent sees the errors once.

`nvs agent hook <agent>` reads the agent's JSON message on standard input and takes the edited path
from it. A path that does not end in `.nvs` ends the command at once. Otherwise it checks the file as
`nvs check <file>` does, in the directory the message names, and never writes an `nvs.toml`. That
directory is the message's `cwd`, or for Cursor the first of its `workspace_roots` when there is no
`cwd`. A clean file prints nothing. For a file with errors it prints the first five errors, a line
with the number of the others, and the command that shows them all. Claude Code gets
`{"decision": "block", "reason": "<the errors>"}`: the edit stays, and the agent is told to fix the
errors. Cursor gets `{"additional_context": "<the errors>"}`. Warnings are not shown. The command
always exits with status 0, so a hook never stops the agent.

The first line `init` prints names the agent it chose, and the variable it found. When you run
`init` yourself in a terminal, no agent is found, and only the stanza is written. `--agent <name>`
installs for that agent instead, and you can give it more than once. `--all` installs for every
agent in the table.

A file that an earlier `init` wrote is kept up to date, whichever agent runs `init` now. So every
person on a team gets the same files. An earlier `init` also wrote `.cursor/rules/novis.mdc` for
Cursor. Cursor reads `AGENTS.md`, so `init` now deletes that file and prints `removed <path>`. If
somebody changed the file, `init` leaves it and prints a note.

**No file states a language fact.** It has no signature, no type and no error message. A copy of a
fact gets old when the language changes, and the agent that reads it cannot tell. So the files
only say which commands to run, and the installed `nvs` gives the answers.

**Run it again after you update `nvs`.** Each file has a fingerprint in its marker. The fingerprint
is computed from the text `init` wrote, so `init` can see whether somebody changed the file:

- A file that is missing is written, and `init` prints `wrote <path>`. A hook that is missing is
  added, and `init` prints `added hook to <path>`. With `--no-hooks` it prints
  `removed hook from <path>`.
- A file that nobody changed, but that an older `nvs` wrote, is replaced with the current text.
  `init` prints `updated <path>`.
- A file that somebody changed is not touched. `init` prints an error that names the file, exits
  with a non-zero status, and writes no file at all. `--force` replaces the changed file.
- When there is nothing to write, `init` prints `up to date`.

Line endings do not count, so a checkout with CRLF line endings has the same fingerprint.
`nvs agent primer` also prints one line on standard error when `init` would change a file: one
that an older `nvs` wrote, or one that the agent reading the primer needs and the project lacks.
A missing hook does not count. So a project that you set up with `--no-hooks` gets no note, and
the next `init` without `--no-hooks` adds the hook.

`--check` writes nothing. It prints `missing`, `outdated`, `edited` or `retired` and the path for
each file that is not current, and `missing hook` and the path for a hook the agent lacks. Then it
exits with a non-zero status. When every file is current it
prints `up to date` and succeeds. You can run it in CI, where no agent is found, so it checks the
stanza and the files that are already there.

These are three runs in a terminal, in a project that has no `AGENTS.md`. The second run writes
nothing. The third run has `--all`, so it installs for every agent:

```text
$ nvs agent init
agent: none detected; pass --agent <name> to install an agent's own files
wrote AGENTS.md
$ nvs agent init
agent: none detected; pass --agent <name> to install an agent's own files
up to date
$ nvs agent init --all
agent: every one (--all)
wrote .claude/skills/novis/SKILL.md
wrote .github/instructions/novis.instructions.md
added hook to .claude/settings.json
added hook to .cursor/hooks.json
```

# A worked session

This example follows a coding agent, which is an AI assistant that writes code. The agent has no
documentation except the `nvs` program. The `nvs agent` commands let it look up the language in that
program. Its task is to print the length of a name. First it runs `nvs agent primer` once. This
command prints a short guide to the language. The agent knows the name of the PHP
function that returns the length of a string, so it searches for that name:

```text
$ nvs agent find strlen
$
```

The command prints no result, and the exit status is `0`. It also writes a message to standard error,
which is not shown here. `nvs agent find` searches the index, a list of everything built in. The
index has each method and enum of `Core`, the namespace of the built-in classes. It also has each
command and setting, and each section of the Novis reference, the manual inside the `nvs` program.
Nothing in the index has that name. So the agent searches for the word "length" instead:

```text
$ nvs agent find length
Core\Str::length(string $s): uint
Core\Bytes::length(bytes $b): uint
Core\Response\Stream::length(): int
Novis\Intl\DateFormat::Length  enum {Short, Medium, Long}
```

The result has three methods and an enum. `nvs agent show` prints the documentation of one method.
For `Core\Str::length`, it shows that this method counts the characters in a string:

```text
$ nvs agent show 'Core\Str::length'
Core\Str::length(string $s): uint

Counts the graphemes in `$s`. A grapheme is what a person counts as one character, so a letter with a combining accent counts once. Every `Core\Str` function counts in graphemes. The result is never a byte count.

params:
  $s  The string to measure.

returns:
  The number of graphemes. The empty string gives `0`.
```

Unicode stores text as code points, one number for each letter or mark. A combining accent is a mark
stored as its own code point after its letter. The two dots on `ë` can be stored this way. Then `ë`
is two code points, but it is still one grapheme.

An agent may also write the program first, without a search. The program below calls the PHP function.
Novis has no function with that name, so `nvs check` reports an error at the call. The error message
suggests `Core\Str::length`. The second block is a part of the message:

```nvs error
<?nvs

string $name = 'Zoë';
echo strlen($name), "\n";
```
```output
The built-in functions are in the `Core` namespace. Write `Core\Str::length($s)`
```

The agent may search first or write the program first. Either way, it ends with the same program,
and `nvs check` finds no error in it. `Zoë` has three graphemes, so the program prints `3`:

```nvs
<?nvs

string $name = 'Zoë';
echo Core\Str::length($name), "\n";
```
```output
3
```

Next, the agent needs to know whether Novis can load class files automatically. It searches for the
word it knows for this, "autoload". In Novis, this word is the name of a statement, not of a
method. So the result has no method. It lists sections of the reference and a flag, in two groups:

- The first two lines have the word in their name. The first line is a section of the reference.
  The second line is the flag `--autoload-map` of `nvs check`.
- The other lines are sections that have the word in backticks in their text.

The agent wants the section on the first line. A result line that names a section starts with the
section's id, such as `programs#autoload-find-a-class-by-its-namespace`. The agent passes that id to `nvs agent show`,
which prints the section:

```text
$ nvs agent find autoload
programs#autoload-find-a-class-by-its-namespace  section: `autoload`: find a class by its namespace
flag: nvs check --autoload-map
programs#require-run-another-file-in-this-frame  section: `require`: run another file in this frame
statements#statement-forms-that-do-not-parse  section: Statement forms that do not parse
attributes#core-route-and-core-access-the-route-table  section: `#[Core\Route]` and `#[Core\Access]`: the route table
attributes#core-route-moved-an-old-path-that-redirects  section: `#[Core\Route\Moved]`: an old path that redirects
attributes#core-program-classes-t-every-class-that-matches-a-query  section: `Core\Program::classes<T>()`: every class that matches a query
testing#running-tests-nvs-test  section: Running tests: `nvs test`
cli#nvs-check  section: nvs check
cli#nvs-test  section: nvs test
cli#nvs-build-compile  section: nvs build --compile
cli#the-verbs  section: The verbs
server#links-between-modules  section: Links between modules
packages#the-rules-for-a-package-s-files  section: The rules for a package's files
packages#nvs-pkg-fetch-and-nvs-pkg-vendor  section: nvs pkg fetch and nvs pkg vendor
editor#what-it-answers  section: What it answers
editor#the-settings-it-contributes  section: The settings it contributes
agents#nvs-agent  section: nvs agent
$ nvs agent show 'programs#autoload-find-a-class-by-its-namespace'
programs#autoload-find-a-class-by-its-namespace  section: `autoload`: find a class by its namespace

# `autoload`: find a class by its namespace

`autoload` tells Novis which folder your classes are in, so your program uses a class by its name
and never loads a file. …
```
