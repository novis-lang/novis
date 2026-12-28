Writes the attributes of an HTML tag from a map.

`Core\Html::attributes` takes a map from attribute name to value. It writes each attribute as
`name="value"`, with one space between two attributes. Write the result inside the tag, after a
space, as in `` html`<input {$attrs}>` ``. Every value is escaped and written in double quotes.

`true` writes the name alone, such as `required`. `false` and `null` leave the attribute out. A
list is joined with spaces, so `"class" => ["btn", "big"]` writes `class="btn big"`. For an
`aria-*` attribute, `true` and `false` write the words `"true"` and `"false"`.

A URL attribute, such as `href`, is checked. If its scheme (the part before the first `:`) is not
`http`, `https`, `mailto` or `tel`, the attribute is left out. So a `javascript:` link from a
visitor is never written.

A name that starts with `on`, such as `onclick`, throws a `LogicError`. The value of such an
attribute runs as JavaScript, and escaping does not make it safe.

Write the attribute names yourself, and never take them from a visitor. Some JavaScript libraries run
the value of an attribute as code. For example, Alpine.js runs the value of `x-init`.

The compiler checks the names in a map that you write inside the call. If such a name is tainted
(text from outside your program), the program does not compile. The compiler cannot check the names
of a map in a variable, so check those names yourself.

**Good to know:** some mistakes are found before the program runs. For example, a call with
`["onclick" => "save()"]` does not compile. If the same map is in a variable, it is checked when the
call runs, and the call throws a `LogicError`.
