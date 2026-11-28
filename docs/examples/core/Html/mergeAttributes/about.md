Merges several maps of HTML attributes into one map.

`Core\Html::mergeAttributes` reads the maps in order. For most attributes, a later value replaces an
earlier one. This is also true for `false` and `null`, so `"disabled" => false` removes `disabled`.
The values of `class` and `style` are joined into one list. For these two, `null` adds nothing.

The result is a new map. Each attribute stays in the place where its name first appears. Pass the
map to `Core\Html::attributes` to write it into a tag. That method also checks the attributes, and it
throws an error on a name such as `onclick`.

**Good to know:** a map that contains a `tainted` value gives a `tainted` result. A `tainted` value
came from outside the program, such as from a visitor.
