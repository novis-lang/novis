Writes the attributes of an HTML tag from a map.

`Core\Html::attributes` takes a map from attribute name to value. It writes each attribute as
`name="value"`, with one space between two attributes. You put the result after the tag name and a
space: `` html`<input {$attrs}>` ``. Every value is escaped and written in double quotes.

`true` writes the name alone, such as `required`. `false` and `null` leave the attribute out. A
list is joined with spaces, so `"class" => ["btn", "big"]` writes `class="btn big"`. For an
`aria-*` attribute, `true` and `false` write the words `"true"` and `"false"`.

A URL attribute, such as `href`, is checked. If its scheme (the part before the first `:`) is not
`http`, `https`, `mailto` or `tel`, the attribute is left out. So a `javascript:` link from a
visitor is never written.

A name that starts with `on`, such as `onclick`, throws a `LogicError`. The value of such an
attribute runs as JavaScript, and escaping does not make it safe.

A name from a visitor is not allowed. If you write a tainted value (text from outside your program)
as a name in the call, the program does not compile. Some JavaScript frameworks run the value of
attributes such as `x-init` as code. The compiler cannot check the names of a map in a variable. Do
not pass a map whose names come from a visitor.

**Good to know:** if you write a name and a value directly in the code and they would throw, the
program does not compile. A value from a variable is checked when the call runs.
