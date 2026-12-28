Writes the attributes of an HTML tag from a map of names and values.

Each attribute is written as `name="value"`, and every value is escaped. Write the result inside the
tag, after a space, as in `` html`<input {$attrs}>` ``.

`true` writes the name alone, such as `required`. `false` and `null` leave the attribute out. A
list is joined with spaces, so `"class" => ["btn", "big"]` writes `class="btn big"`.

A URL attribute, such as `href`, is checked. If its scheme (the part before the first `:`) is not
`http`, `https`, `mailto` or `tel`, the attribute is left out. So a `javascript:` link from a
visitor is never written.

A name that starts with `on`, such as `onclick`, throws a `LogicError`, because its value runs as
JavaScript.

**Good to know:** write the attribute names yourself, and never take them from a visitor. Some
JavaScript libraries run the value of an attribute as code. In a map that you write inside the call,
a tainted name (text from outside your program) does not compile. The compiler does not check the
names of a map in a variable, so check those names yourself.
