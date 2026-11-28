Writes the attributes of an HTML tag from a map.

`Core\Html::attributes` takes a map (an array with string keys) from attribute name to value. It writes each attribute as
` name="value"`, with one space in front, so you put the result right after a tag name:
`` html`<input{$attrs}>` ``. Every value is escaped and written in double quotes.

What is written depends on the value. `true` writes the name alone, such as `required`. `false` and
`null` leave the attribute out. A list is joined with spaces, so `"class" => ["btn", "big"]` writes
`class="btn big"`. For an `aria-*` attribute, `true` and `false` write the words `"true"` and
`"false"`.

A URL attribute, such as `href` or `src`, is checked. If its scheme (the part before the first `:`) is not `http`, `https`, `mailto`
or `tel`, the attribute is left out. So a `javascript:` link from a visitor is never written.

A name that starts with `on`, such as `onclick`, throws a `LogicError`. The value of such an attribute runs as JavaScript,
and escaping does not make it safe.

**Good to know:** when you write the map directly in the call, with fixed names and values, an entry that would throw does not
compile. A value that is computed is checked when the call runs.
