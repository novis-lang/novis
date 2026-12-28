Sends one email and returns its `Message-ID`, a random ID in the header of that name.

The first argument names a `[mail.<name>]` block in `nvs.toml`, with the server, password and
sender.

A `string` body is sent as plain text. A `Core\Html\Markup` body is sent as HTML, with a
plain-text version made from it. A `tainted` value comes from the request or another outside
source, such as a form field. A `tainted` body is always sent as plain text.

Options add `cc`, `bcc`, `replyTo`, `attachments` and more. Every address may be `tainted`. An
address with a line break, a space or a second `@` throws a `RuntimeError`.

If the server is down or does not accept the message, `send` throws a `Core\Mail\SendError`, which is
an `IOError`. A queued job (work that runs later) tries again only when the error's `kind` is
`TryLater`. You cannot pass a `Markup` value to a job, so build the HTML in the job.

Save the `Message-ID` to match replies. A reply has it in its `In-Reply-To` header.

The CSS of a `<style>` element is copied into the `style` attribute of each element it matches.
`Core\Mail::preview` shows the result.
