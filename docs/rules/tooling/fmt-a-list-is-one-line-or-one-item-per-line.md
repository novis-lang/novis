A list has two layouts: every item on one line, or one item per line. The lists are a call's
arguments, including `new`'s; the parameter list of a function, a method or an anonymous function; an
array literal; an anonymous object; a shape type; an enum's case list; and the options bag of an
`autoload` line.

A list is **broken** when a line break its author wrote sits at the list's own level: after the
opener, between two items, or before the closer. A break inside an item — a function body, a nested
array, a nested call, a heredoc — belongs to that item and never breaks the list around it. The one
exception is an item that is a broken operator chain, call chain or ternary: it breaks the innermost
list holding it (`rule:tooling/fmt-a-broken-item-breaks-its-list`).

| Written | Formatted |
|---|---|
| no break at the list's own level | one line, however long |
| a break after the opener, between two items, or before the closer | the opener ends its line, each item starts a line one level in, a trailing comma follows the last item, and the closer starts a line at the indentation of the opener's line |

```nvs
$order = Shop::place($customer,
    $basket, $address);

$order = Shop::place(
    $customer,
    $basket,
    $address,
);
```

The first statement formats to the second. Any other item that spans several lines moves in with its
first line and keeps the layout its own rules give it, so a call whose last argument is a function with
a multi-line body and no break between its arguments stays as written:

```nvs
array<string> $names = Core\Arr::map($users, fn(User $user): string => {
    return Core\Str::upper($user->name);
});
```

An enum's body is its case list, so the enum's braces are the list's opener and closer. An enum whose
cases are on one line keeps its `{` on the `enum` line, with one space inside each brace. A broken one
takes the declaration layout `rule:tooling/fmt-base-style-is-per` gives every other body, the `{` on a
line of its own:

```nvs
enum AxisPosition { Left, Right }

enum Permission: uint
{
    Read = 0b001,
    Write = 0b010,
}
```

An `autoload` line's options bag is a list on its own, and its paths are not items of it. On one line
it is spaced as an anonymous object is, and a broken one has one key per line:

```nvs
autoload('../src', { prefix: 'App', code: true });

autoload(['../src', '../lib'], {
    prefix: 'App',
    code: true,
    routes: true,
});
```

A comment inside a broken list stays on the line of the item it follows, or keeps a line of its own
when it was written on one. A line comment breaks the list it sits in, because a line break follows
it. `match` arms keep their own rule (`rule:tooling/fmt-novis-constructs`).

**Declined:**
- **Keeping several items per line in a broken list.** That is the packing a width-fitting printer
  does, and it gives a list a third layout.
- **One enum case per line always.** It needs no exception to the Allman brace, but turns every
  two-case enum into four lines.
