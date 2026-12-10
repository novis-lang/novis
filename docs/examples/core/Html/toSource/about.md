Gives you the HTML inside a `Core\Html\Markup` value as a normal `string`.

A `Core\Html\Markup` value is HTML that is safe to write into a page. You cannot cast it with
`as string`, so `Core\Html::toSource` is the only way to get the text. The `Markup` value does not
change.

The second argument is the reason: a short text that tells the next reader why the program needs the
text. You write it in quotes or as a `const`, with at least one letter or digit. A reason in a
variable or an empty reason does not compile. The reason is for people who read the code, and the
program does not use it. You
cannot pass `Core\Html::toSource` as a method reference, because each call needs its own reason.

You need the text when HTML goes to a cache, a database column, a file or a JSON response.

**Good to know:** the text stays escaped. For a `Markup` from `Core\Html::escape('a & b')`, the
result is `a &amp; b`. The examples show the text, a reason kept in a `const`, and HTML inside a
JSON response.
