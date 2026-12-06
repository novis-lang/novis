Sends one email and returns its `Message-ID`, a random ID in the header.

The first argument names a `[mail.<name>]` block in `nvs.toml`, with the server, password and
sender.

A `string` body is sent as plain text. A `Core\Html\Markup` body is sent as HTML, with a
plain-text version made from it. A `tainted` body is always plain text. A tainted value comes from
the request or another outside source, such as a form field.

Options add `cc`, `bcc`, `replyTo`, `attachments` and more.

Every address may be `tainted`, and `send` checks each one.
An address with a line break, a space or a second `@` throws a `RuntimeError`.

A server that is down or refuses the message throws a `Core\Mail\SendError`, which is an
`IOError`. The error's `kind` property says why the send failed. A queued job tries the send again
only when the error's `kind` is `TryLater`.

Save the `Message-ID` to match replies. A reply has it in its `In-Reply-To` header.

## Styling a mail

The CSS of a `<style>` element is copied into the `style` attribute of each element it matches.
`Core\Mail::preview` shows the result.

## Sending from a queued job

A job cannot contain a `Markup` value. Give the job the data, and build the HTML in the job. For
stored HTML, the job calls `Core\Taint::assertTrusted` and then `Core\Html::fromSource`.
