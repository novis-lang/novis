Reads a raw email message into a `Core\Mail\Message`.

You pass the whole message as a `string` or as `bytes`. It can be an `.eml` file, the message a
mail provider posts to your webhook, or an Outlook `.msg` or `.oft` file.

A `winmail.dat` attachment from Outlook is replaced by the files and the text inside it. A signed
message (`application/pkcs7-mime`) is opened without checking the signature. A file in the body
that is written as uuencode, an old way to write a file as text, becomes an attachment.

A broken message is not an error. A missing value is `null`, an empty array or an empty string. An
Exchange address with no normal email address is left out, so `from()` can be `null`. A part is one
piece, such as the text or a file. Novis reads 16 levels of parts inside parts, and
the first 1,000 parts.

**Good to know:** every value is tainted: it comes from outside your program. Check or escape
it before you use it.

**The examples below** read a webhook message, an `.eml` file, a list with a broken message, a
`.msg` file and a `winmail.dat` file, and show inline images on a page.
