Sends one email and returns its Message-ID, a random ID in the header.

The first argument is the name of a `[mail.<name>]` block in `nvs.toml`. The block has the
server, password and sender.

A `string` body is sent as plain text. A `Core\Html\Markup` body is sent as HTML, with a
plain-text version made from it. Text from a form is `tainted` and always sent as plain text.

Options add `cc`, `bcc`, `replyTo`, `attachments` and more.

An address with a line break, a space or a second `@` throws a `RuntimeError`. A line break in the
subject or a name cannot add a header line, such as `Bcc:`. An unreachable server throws an
`IOError`. A TLS error names the cause and the fix ([TLS connections](/guides/how-to-use/tls-connections/)).

Save the Message-ID: replies and failed-delivery mails contain it.

## Styling a mail

The CSS of a `<style>` element is copied into the `style` attribute of each element it matches.
`Core\Mail::preview` shows the result.

Under `nvs test`, nothing is sent, and `Core\Test::sentMail` returns each message.

## Sending from a queued job

A `Core\Queue` job is saved in a database, so it cannot contain a `Markup` value. Give it the
data and build the HTML there.
