`foreach` visits every element of an array, a generator or any object you can iterate. Write
`foreach ($subject as var $value)`, and the body runs once for each element.

`var` gives the variable the type of the values in `$subject`. You may get the key too, with
`var $key => var $value`. An array's key is a `string`, an enum case, or a `tainted string` when it can
come from outside your program. You can write the type in place of `var`, as in
`string $key => int $value`. A loop variable without `var` and without a type does not compile.

The value variable is a copy. With `inout`, as in `foreach ($rows as inout var $row)`, each write to
`$row` also changes the element in `$rows`. The syntax `&$value` does not compile.

A loop visits the elements the array had when it began. Adding or removing elements does not change
which elements it visits. In an `inout` loop, the body may remove the current element from `$rows`. A
later write to `$row` then throws a `LogicError`.

Examples 07 and 08 do not compile.
