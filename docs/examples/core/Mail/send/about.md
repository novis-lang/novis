Sends one email and returns its Message-ID, a random ID in the header.

The first argument is the name of a `[mail.<name>]` block in `nvs.toml`. The block has the
server, password and sender.

A `string` body is sent as plain text. A `Core\Html\Markup` body is sent as HTML, with a
plain-text version made from it. Text from outside the program, such as a form field, is
`tainted`. A `tainted` body is always sent as plain text.

Options add `cc`, `bcc`, `replyTo`, `attachments` and more.

A `tainted` address compiles in `to`, `cc`, `bcc` and `replyTo`. `send` checks every address.
An address with a line break, a space or a second `@` throws a `RuntimeError`. A line break in the
subject or a name cannot add a header line. A server that cannot be reached throws an
`IOError`. See [TLS connections](/guides/how-to-use/tls-connections/) for TLS errors.

Save the Message-ID. A reply contains it in its `In-Reply-To` header. So you can find the message
that a reply answers.

## Styling a mail

The CSS of a `<style>` element is copied into the `style` attribute of each element it matches.
`Core\Mail::preview` shows the result.

Under `nvs test`, nothing is sent, and `Core\Test::sentMail` returns each message.

## Sending from a queued job

A job cannot contain a `Markup` value. Give the job the data, and build the HTML in the job. For
stored HTML, the job calls `Core\Taint::assertTrusted` and then `Core\Html::fromSource`.
