Turns HTML text that your program trusts into a `Core\Html\Markup` value.

Use it for HTML that is not written in your code as a text in quotes. Two examples are a mail
template in a file of your project, or a piece of a page that you stored with `Core\Html::toSource`.
The text is not checked or changed. If you call `Core\Html::toSource` and then `fromSource`, you get
the same text.

The second argument is the reason: a short text that says why this HTML is safe. You write it in
quotes, or as a `const`. It must contain at least one letter or digit. A reason in a variable does
not compile, and an empty reason does not compile either. You cannot use `Core\Html::fromSource` as a
method reference, because a call through it has no written reason.

Text from outside the program has the type `tainted string`. This is true for text from a visitor, a
database, a cache or a queued job. A `tainted` text does not compile here. For HTML from a visitor,
use `Core\Html::sanitize`. For HTML that your own program stored, call `Core\Taint::assertTrusted`
first.

The examples below show a mail template from a file, a cached piece of a page, and a queued job that
sends stored HTML.
