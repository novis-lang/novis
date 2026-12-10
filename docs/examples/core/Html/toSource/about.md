Gives you the HTML inside a `Core\Html\Markup` value as a normal `string`.

A `Core\Html\Markup` value is HTML that is safe to write into a page. You cannot cast it to a
`string` with `as string`. `Core\Html::toSource` is the only way to get the text. The text is
returned exactly as it is, so `&amp;` stays `&amp;`. The `Markup` value does not change.

The second argument is the reason: a short text that tells the next reader why the program needs the
text. You write it as text in quotes, or as a `const`. It must contain at least one letter or digit.
A reason in a variable does not compile, and an empty reason does not compile either. The program
does not use the reason when it runs. You cannot pass `Core\Html::toSource` as a method reference. The
reason must be written in each call.

You need the text when HTML goes somewhere that is not the page: a cache, a database column, a file,
or a JSON response.

**Good to know:** the text stays escaped. For a `Markup` from `Core\Html::escape('a & b')`, the
result is `a &amp; b`. The examples show the text, a reason kept in
a `const`, and HTML inside a JSON response.
