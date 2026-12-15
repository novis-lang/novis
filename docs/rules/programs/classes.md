```nvs
$found = Core\Program::classes<Plugin>({
    hasMethod: 'render',
    declares: 'writableRows',
    withAttribute: Core\Route::class,
    inNamespace: 'App\Admin',
    alsoIs: [Auditable::class],
});
foreach ($found as var $class) {
    $class->name;      // string: the full class name
    $class->matches;   // only with withAttribute
    $class->create();  // T
}
```

The compiler answers the query: the list is known before the program starts, so the call is replaced
with it. It is the one member that lists a program's classes.

**`<T>` is optional.** Membership is `is`: a class is listed when it implements or extends `T`, and a
concrete `T` lists itself (`nvs_hir::implementors`). Without `<T>` the query lists every discoverable
class and the row's `T` is `object`. `T` is an interface or a class, and any other type is `E0743`.

**`C` is a callable type returning `T`**, `callable(): T` where the call writes none:
`Core\Program::classes<Tab, callable(Db, User): Tab>()` gives `$class->create($db, $user)`. A `C` that
is not a callable returning `T` is `E0838`.

**The five filters are all optional and all joined with AND**, in a trailing options bag written in the
call, `{ hasMethod: 'render' }`, as every `Core` options bag is (`rule:core-api/shape-rules`):

- `hasMethod: 'name'`: the class declares or inherits a method of that name, as
  `Core\Reflect\ClassInfo::hasMethod` answers for it. Any visibility and a static method count, and a
  property hook is no method.
- `declares: 'name'`: the class itself declares a method of that name. An inherited one does not count.
- `withAttribute: X::class`: `X` is written on the class itself, on one of its methods or on one of its
  properties, a promoted constructor parameter included. A method or property counts where
  `Core\Attributes::get<X>` would find `X` on it for that class, so an inherited member counts and an
  attribute on a parent class does not. An `X` that is not an attribute declaration is `E1008`.
- `inNamespace: 'App\Admin'`: the full class name starts with that namespace followed by `\`. It
  matches whole segments, so `App\Admin` does not list `App\AdminTools\Page`. A leading `\` is ignored.
- `alsoIs: [A::class, B::class]`: every listed class is also each of these types, by `is`. The row type
  stays `T`, and each entry is an interface or a class (`E0743`).

**Every filter value is a literal**: a string literal, an `X::class`, or an array literal of
`X::class`. A value that is not one, an empty string and an empty array do not compile (`E1027`). The
query is answered while compiling, and a value known only at run time would answer nothing.

**The order is the full class name, always**, so it never depends on the order a folder is read in.

**The scope is the discovery scan's** (`rule:programs/autoload`): a class in a folder with
`discoverable`, the entry, and the files it `require`s. An abstract class is never listed, and a
`#[TestOnly]` class is never listed, under `nvs test` too
(`rule:testing/a-test-only-declaration-is-test-code`). A query is a use of every class it lists, and of
each listed constructor whether or not `create()` is called, so a `[[restrict]]` row on a class or on
`Class::constructor` applies to it (`rule:packaging/a-restriction-limits-where-a-declaration-is-used`).
A row passed to another function no longer knows its query, so the use is counted at the query.
The scan is opt-in: a program that calls no `classes`, no route-table
member of `Core\Router` or `Core\Request` and no `Core\Command::run` performs no scan.

**The row is `Core\Program\FoundClass<T, C, A>`**, invariant in all three. `A` is the declaration
`withAttribute` names, or `null` without it. A written row type may leave out trailing parameters:
`FoundClass<T>` is `FoundClass<T, callable(): T, null>`, and `FoundClass<T, C>` is
`FoundClass<T, C, null>`.

- `name` is the full class name, a read-only `string`.
- `matches` is `array<{member: string, target: string, attribute: A}>`, one entry per place `A` is
  written: the class first, then its own members in the order written, then inherited members from the
  nearest parent outward. An entry is a shape, read with `->`. Reading `matches` on a row whose `A` is
  `null` is `E1028`. A `withAttribute` declaration whose sites include none of class, method and
  property could never be found, and is `E1029` at the query.
- `create(...)` takes `C`'s parameters and returns a new `T`; its arguments are checked against `C` as
  a call's are. Each listed constructor is checked at the query as a written `new` would be: one that
  `C`'s arguments cannot call is `E0839`, naming the class, and one the query cannot see is `E0471`.
  Both are raised whether or not `create()` is called.
- Without `C`, a listed class whose constructor needs an argument is `E0744` at each `create()` call,
  naming the class, so a query that never creates lists it freely. The check joins each `create()` with
  every query of the row's type once the whole program is checked, so a row passed to a function in
  another file still reaches its query.
- `create()` dispatches through the row's class. For each listed class and each distinct `C`, codegen
  emits one static method, `create#<digest of C's parameter types>`, that runs the written `new` with
  `C`'s arguments and fills defaults as a written `new` does. `$class->create(...)` looks that name up
  on the descriptor of the row's class. `FoundClass` is invariant and no program can make a row, so
  every row's `C` is one a query registered, and the lookup always finds it. No code address is ever a
  value, and no new table or instruction exists for it.

Nothing else is on the row: `Core\Reflect\ClassInfo::forClass($class->name)` reads the rest of a
class, its parent and interfaces included (`rule:core-classes/reflect`). A hierarchy reader on
`ClassInfo` is not declined: the query gives a program a list of classes to filter.

- **Memory:** a row of a query without `withAttribute` is built once per compiled unit, as an
  immortal object every worker reads: one object and one string per listed class per distinct query,
  for the unit's lifetime. It is built per unit and not per worker because an object built per
  worker joins the live list of whichever context is current, and that context's teardown would free
  it under the array. The rows are one constant array per worker, and reading it costs one
  reference count and allocates nothing. A row has no slot a program can write, so a shared row shows
  a request nothing another request did. `create()` costs the `new` it runs, one descriptor read and
  one indirect call. Compiling costs one function per listed class per distinct `C`.
- **A `withAttribute` query builds its rows each time it runs.** A payload is an anonymous object,
  and a program can write to one: an anonymous object's fields are writable
  (`rule:types/shape-type`), and `matches` would hand every request the same payload object. So each
  evaluation builds one row, one `matches` array and one payload object per match, charged to the
  request and freed with the array, as `Core\Attributes` builds a payload at each retrieval.

**An edit under a scanned folder reaches the next compile of the query**
(`rule:config/an-edit-reaches-the-next-request-without-a-restart`). A new file changes the listing of
its folder, which a unit already records. A method added or an attribute removed changes a file the
query read: the checker reads every listed class's file to test the filters, so that file is in the
program's read set, and its digest is in the unit's key and the manifest. No digest of its own is kept
per query. `crates/nvs-cli/tests/live_edit.rs` and the miss case of `whole_hit.rs` hold it.

**Declined:**
- **An OR or NOT filter.** Two queries and a merge give OR, and a loop that skips gives NOT.
- **Abstract classes in the list.** An abstract class cannot be created, and `<T>` with an abstract
  class already lists its concrete classes.
- **Free functions in the list.** A function has no class to create and no row to read.
- **A sort option.** The order is the full class name, and any other order is the program's own sort.
- **An `extending<T>()` member.** `<T>` with `is` covers extending, and a second word for the same walk
  makes a program learn which one applies.
- **A route listing, `Core\Router::routes()`.** `classes({ withAttribute: Core\Route::class })` gives each
  route method's `#[Route]`, and a second query gives its `#[Access]`.
- **A retrieval that takes an instance**, `Core\Attributes::get<T>($view, 'render')`. Inside a loop the
  variable is typed as the interface, so no call of that shape could be accepted; `matches` carries the
  payloads instead.
- **An interface that requires an attribute.** An interface states methods a caller calls, and an
  attribute is read by the query that lists the class.
- **Class names to pass to `Core\Reflect::construct`.** It moves the constructor check from the query to
  run time, and the arguments lose their static types.
- **Filters written as named arguments, `classes<Plugin>(hasMethod: 'render')`.** A named argument
  fills a parameter and never an option of a bag, and teaching it to fill one for this member alone is
  a second call grammar.
- **A `switch` on the row's position in its query to dispatch `create()`.** A row passed to another
  function no longer knows its query.
- **A first-class callable of `create`, `$row->create(...)`.** It is `E0793`, because the card row
  declares a variadic parameter. A closure that calls `$row->create` with its arguments is the same
  callable, and a second path to it buys no speed and no safety.
