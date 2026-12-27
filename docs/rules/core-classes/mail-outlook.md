`Core\Mail\Message::parse` reads a `.msg` or `.oft` file when its bytes start with the compound file
signature `D0 CF 11 E0 A1 B1 1A E1`, and gives the same `Core\Mail\Message` an `.eml` of that mail
gives. An RFC 5322 message cannot start with those bytes, so this is no guess
(`rule:errors/ambiguous-input-refused`). It is the same entry point and the same class: one 8-byte
compare, so a program that reads `.eml` pays nothing more. `raw()` returns the bytes as given, and
`uid()` is `null`. It never throws, as for an `.eml` (`rule:core-classes/mail-receive`): a compound
file that is not a message, such as a `.doc`, is an empty message whose `raw()` is its bytes, and a
broken property, stream or attachment is skipped while the message keeps the rest. Every value is
`tainted`.

**The compound file.** The `cfb` crate (MIT) reads the [MS-CFB] container from memory and writes the
rebuilt embedded message below. A declared stream size is never trusted: every read stops at the
input's length, and a sector chain is followed at most (input length ÷ sector size) steps, so a loop
stops. A property list can name one stream thousands of times, so all reads of one file together give at
most 16 times the input's length, and a stream past that is skipped. The copy in `vendor/cfb` finds a
name in a map whose hash has a random key. Upstream's `fnv` has none, so a file could choose names that
made opening it cost the square of its size. A limit on the number of names is declined, because it would
refuse a message with many recipients.

**Property values.** Property ids are [MS-OXPROPS]. One code path reads both string forms.
`PT_UNICODE` (`0x001F`) is UTF-16LE. `PT_STRING8` (`0x001E`) is decoded through `encoding_rs` with
`PidTagInternetCodepage` (`0x3FDE`), else `PidTagMessageCodepage` (`0x3FFD`), else windows-1252. A
value over 8 bytes is read from its own stream. One stream gives at most 10,000 properties.

**Transport headers first.** When `PidTagTransportMessageHeaders` (`0x007D`) is present, the mail came
over SMTP, and its headers are parsed by `mail-parser` exactly as an `.eml`'s are. They decide
`header()`, `from()`, `to()`, `cc()`, `replyTo()`, `date()`, `messageId()`, `inReplyTo()`,
`references()`, `kind()`, `answers()` and `bounceTag()`. MAPI properties fill only what they lack.

**Without transport headers** (a draft, a sent item, an `.oft`):
- `subject()` is `PidTagSubject` (`0x0037`), and `messageId()`, `inReplyTo()` and `references()` are
  `0x1035`, `0x1042` and `0x1039`.
- `from()` is the sent-representing sender, as the `From` header is: `0x5D02`, else `0x0065` when its
  type `0x0064` is `SMTP`, then the sender's `0x5D01`, else `0x0C1F` when `0x0C1E` is `SMTP`. The name
  is `0x0042`, else `0x0C1A`.
- `to()` and `cc()` come from the recipient table by `PidTagRecipientType` (`0x0C15`) 1 and 2. The
  address is `0x39FE`, else `0x3003` when `0x3002` is `SMTP`, and the name is `0x3001`. At most 1,000
  recipients are read. Bcc is not read, because no reader returns it.
- `date()` is `PidTagClientSubmitTime` (`0x0039`), else `PidTagMessageDeliveryTime` (`0x0E06`), in
  UTC, else `null`.
- `header()` returns an empty array, and `replyTo()` is empty.

An Exchange address (`/O=.../CN=...`) with no SMTP form is left out of its list, as any mailbox
without one `@` is, so `from()` is then `null`. `kind()` is classified from the transport headers, or
from a header-only message when there are none. A bounce saved from Outlook has no RFC 3464 parts, so
it is `Other`; a program reads bounces through `Core\Imap`, where mail is MIME.

**The body.** `html()` is `PidTagHtml` (`0x1013`, decoded with the code page above), else the HTML
inside `PidTagRtfCompressed` (`0x1009`) when that RTF has `\fromhtml1` ([MS-OXRTFEX]), else `null`.
`text()` is `PidTagBody` (`0x1000`), else `null`. RTF is never converted to text.

**Compressed RTF** ([MS-OXRTFCP]) has a 16-byte header with `compSize`, `rawSize`, the type `LZFu` or
`MELA`, and a CRC. It uses the 207-byte preset dictionary and a 4096-byte window. One 2-byte token
writes at most 17 bytes, so a `rawSize` over 9 × `compSize` is a lie, and that body is skipped, as is
one whose CRC does not match. Output stops at `rawSize`. The RTF is freed as soon as its HTML is out.

**Attachments.** Only an attachment by value (`PidTagAttachMethod` `0x3705` = 1) is read:
- its bytes are `0x3701`, and its name is `0x3707`, else `0x3704`, repaired as an `.eml`'s is;
- its type is `PidTagAttachMimeTag` (`0x370E`) when it is a valid media type, else the type its bytes
  show;
- its content id is `0x3712`, and a hidden attachment (`0x7FFE`) is kept, because inline images are
  hidden.

By reference (2, 4, 7) is left out, because the file is not in the message, and OLE (6), because it is
an embedded Office object. Named properties are not read, because no reader needs one.

**An embedded message** (method 5) is a `.msg` attachment. Its sub-storage is written out as a
standalone compound file: the property stream header grows from 24 to 32 bytes, and the root's
`__nameid_version1.0` is copied in, so Outlook opens the file. Its type is
`application/vnd.ms-outlook`, and its name is its subject plus `.msg`, repaired, or `message.msg` when
the subject gives no name. `parse` reads its bytes again, as a forwarded `.eml` is read from its
`message/rfc822` attachment, whose bytes are the whole message it forwards. The root is level 1, and
each embedded message one more: a message past level 16 is left out of the file written for the one
above it, so the count holds however many times a program parses an attachment again.

**A signed `.msg`.** Message class `IPM.Note.SMIME.MultipartSigned` has an attachment whose bytes are
a whole `multipart/signed` MIME entity. `mail-parser` parses it, and its text, HTML and attachments
replace the `.msg`'s own, which are often a placeholder. `IPM.Note.SMIME` carries a PKCS #7 blob, read
by the opaque S/MIME unwrap of `rule:core-classes/mail-receive`. The outer headers and addresses stay.

**`winmail.dat`** ([MS-OXTNEF]). A part of an `.eml` is TNEF when its type is `application/ms-tnef` or
its name is `winmail.dat`, and its bytes start with `78 9F 3E 22`:
- Its attachments replace it in `attachments()`. `attAttachRendData` starts each one, its bytes are
  `attAttachData`, and its name is the long file name in `attAttachment`'s MAPI properties, else
  `attAttachTitle` decoded with `attOemCodepage`.
- Its MAPI body (`0x1013`, `0x1009`, `0x1000`) fills `html()` only when the MIME message has none,
  and `text()` only when the MIME message has none. Without `0x1000`, the text is the legacy
  `attBody`, decoded with `attOemCodepage`, because older writers put the plain body only there.
- The MAPI properties of `attMSGProps` and `attAttachment` are decoded by the `.msg` property code,
  through a TNEF framing.
- An attribute with a bad checksum is skipped. A length past the input stops the read, and the part
  stays as it was, because a half-read `winmail.dat` must not hide the original.
- A message inside TNEF is left out.

**Bounds**, counted before descending, each one's overflow skipped and never thrown: the 16 levels of
`rule:core-classes/mail-receive` are shared by embedded `.msg` files, signed content and nested MIME,
so a message past them is left out. Attachments count toward its 1,000 parts.

**What it spends** (`rule:programs/memory-priority`): nothing for a program that never calls `parse`,
and one 8-byte compare plus one type check per attachment for an `.eml` without TNEF. A `.msg` or TNEF
message holds its raw bytes and the decoded values, about 2 to 3 times the file, per message, charged
to the request and freed with its last reference. While it runs, compressed RTF needs up to 9 times
its stream, and a rebuilt embedded message one more copy of its bytes.

**Reading a file stops at the request's memory limit.** An open RTF group takes a record of 16 times its
one byte, and a property of 16 bytes a larger entry. Text in a code page of one byte takes up to three times
its bytes. So each copy, each decoded text and each table asks the limit before it grows. A refusal ends the
request with the limit's `FATAL`. It costs one comparison per value. Declined: a fixed number of open groups
or properties, which still passes a small limit.

An entry of the file's directory has 128 bytes and takes several times that in memory, for its name, its place
in the index and the sets that check the tree. So `vendor/cfb` asks through `cfb::growth` before its directory
or a sector table grows, for the file it reads and for the embedded message it writes. Declined: one ask before
the file is opened, for the most its size could need, because it would refuse a large file that is mostly one
attachment.

**Declined:**
- **`.pst`, `.ost`, mbox, `.emlx` and every other container.** `parse` reads one mail. A mailbox file
  can be many gigabytes, it does not fit a value read once per request, and it is migration work.
- **Converting RTF to text.** `PidTagBody` is there in practice, and an RTF reader is a large surface.
- **Named properties, and the calendar, contact and task fields.** No reader returns them.
- **OLE and by-reference attachments.** They are not files in the message.
- **A message inside TNEF.** It is rare, and it would need TNEF inside TNEF.
- **Classifying a `.msg` bounce from its MAPI report class.** Bounces are read through `Core\Imap`,
  where they are MIME.
- **A new class or reader for Outlook files.** One `parse` and one `Core\Mail\Message` serve every form,
  so a program handles them all with the same code.
