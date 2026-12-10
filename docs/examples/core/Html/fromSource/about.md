Turns HTML text that your program trusts into a `Core\Html\Markup` value.

Use it for HTML that is not written in your code as a text in quotes, such as a mail template in a
file, or a piece of a page that you stored with `Core\Html::toSource`. The text is not checked or
changed.

The second argument is the reason: a short text that says why this HTML is safe. You write it in
quotes, or as a `const`, and it must contain a letter or a digit. Any other reason does not compile.
You cannot use `Core\Html::fromSource` as a method reference.

Text from a visitor, a database, a cache or a queued job has the type `tainted string`, and it does
not compile here. For HTML from a visitor, use `Core\Html::sanitize`. For HTML that your own program
stored, call `Core\Taint::assertTrusted` first.

The examples show a mail template from a file, a cached piece of a page, and a queued job that sends
stored HTML.
