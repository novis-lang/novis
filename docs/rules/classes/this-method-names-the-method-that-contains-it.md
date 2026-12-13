`Core\Reflect::thisMethod(): string` returns the name of the method whose body contains the call, as
the method declares it, and nothing else. In `Shop\Cart::save` it is `save`, and in a constructor it
is `constructor`. The qualified name is `self::class . '::' . Core\Reflect::thisMethod()`. The
compiler replaces every call with that name as a string constant, so the call never runs and the
program pays nothing for it.

**Which method.** The one whose body contains the call, read from the source:

- An anonymous function written in a method gives that method's name, at any depth, as `self::class`
  gives that method's class inside one. The function has no name of its own, and the method it is
  written in is what the reader sees.
- A method an `extend` block adds gives its own name
  (`rule:classes/an-extend-block-adds-members-to-a-type`), and so does an interface method with a body
  (`rule:classes/interface-default-methods`).
- Every other place does not compile, with one error code, `E1026`: a script's top-level code, a property's
  default value, a constant's value, an attribute argument and a property hook's body. A hook is not a
  method, and a made-up name such as `get` would be a name no method has. The help says to write the
  name as a string there. A method parameter's default value follows
  `rule:classes/a-constant-value-is-folded-when-the-program-compiles`: a call that does not fold there
  does not compile.
- The method reference `Core\Reflect::thisMethod`, written with no `()`, does not compile, with the
  same code, because the name exists only while compiling. At a constant's value, a property's default
  value and an attribute argument, `E1026` comes ahead of the error those places give any other call. The member's run-time symbol throws a `RuntimeError`, as `Core\Path::thisFile`'s does, so nothing
  reaches it with a wrong answer.

A place that does not compile can be allowed later without breaking a program, and a wrong name
cannot be taken back, so a place this rule does not name stays an error until a rule names it.

**The fold.** The checker knows the method from the environment it checks a method body in, which an
anonymous function's body inherits. It records the name under the call's span in the checked unit's
expression table, apart from class-constant reads and written paths, which the editor's index and the
path checks read. `nvs-ir` lowers the entry to a string constant and no call, as it lowers
`Core\Path::thisFile()` (`rule:programs/relative-paths-resolve-from-their-file`). The result is not
`tainted`: the text is the program's own source, never a request's.

**What it costs** (`rule:programs/memory-priority`). Nothing when the program runs: the call is the
same string constant a quoted string is. While compiling, one string per call site in the checked
unit's table, freed with the unit, and nothing per request. What it buys is a name that follows a
rename, where a hand-written string goes stale and nothing checks it, for one `Core` member and no
new syntax.

**Declined:**

- **`__METHOD__` and `__FUNCTION__`.** Novis has no magic constants
  (`rule:classes/no-free-functions-or-constants`), and they stay `E0319`, whose help names this member
  and `self::class`. A `Core` member makes the syntax unnecessary.
- **A second member for the qualified name.** It is one concatenation with `self::class`, and the
  plain name is the part with no other syntax and the one a `Core\Reflect\MethodInfo` lookup takes.
  Novis has no free functions, so there is no function name and no namespace to add.
- **A home on `Core\Debug`.** The name is used in production code, in logs, error messages and cache
  keys, not only while debugging. `Core\Reflect` reads the program's own classes, and the `this`
  prefix matches `Core\Path::thisFile`.
- **A name inside a hook**, such as `get` or the property's name. Neither is a method's name, and a
  `Core\Reflect\MethodInfo` lookup would find nothing under it.
