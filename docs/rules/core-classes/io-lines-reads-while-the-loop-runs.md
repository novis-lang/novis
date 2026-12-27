`Core\IO::lines` opens a file at the call and reads it one line per step while the `foreach` over it
runs. The call goes through the read door with the own-file rule `Core\IO::read` uses, so a file
that is missing, denied or cannot be opened throws at the call. Nothing is read until the loop asks
for the first line.

**A line is what `Core\Str::lines` says it is.** Each `advance()` reads the file through one buffer
up to the next line ending, and splits with the same function `Core\Str::lines` splits with: `\n`,
`\r\n` and a lone `\r` each end a line, a line ending at the end of the file adds no empty last
line, and an empty file has no lines. A `\r` at the end of the bytes read so far waits for the next
read before it ends a line, so a `\r\n` split across two reads is one ending.

**Each line is checked as it is read.** A line that is not UTF-8 throws `RuntimeError` at the step
that reaches it, and the message names the byte offset in the file. The lines before it are already
given. A read that fails throws `IOError` at its step, and a path that names a folder throws there
on a platform that opens one.

**A line of any length stops at the request's limits.** The deadline is read once before each read of
the file, so `cpu_time` and `wall_time` end a step inside one long line. Each byte is searched for a
line ending once, and a search goes on where the last read stopped, so a line costs time in its length
alone. A line that is already in the buffer costs neither read.

**The lines are a stream, and a stream is read once.** `Core\IO\Lines` is its own iterator, with
`iterate()`, `advance()` and `current()`, as `Core\IO\Walk` is. A second loop over the same value
goes on where the first stopped, and after the end it gives nothing. The file closes at the end of
the file, at a throw inside the loop, and when the program lets go of the value after a `break`.

**The open file stays in the task that opened it.** It is filed on the request with
`Ctx::hold_open_reader`, so `Core\IO\Lines` is a host handle, freed by its object's `free` hook, and
not written to bytes. A program that hands lines to another task reads them first.

**The recorded `file` event is one per call**, as `Core\IO::read`'s is: the steps are not events.

- **What it spends:** one open file and one 64 KiB buffer per value until it closes, and the line
  being read. A line longer than the buffer grows it, and each growth is asked of the request's
  memory limit, and of the one-read limit `Core\IO::read` is held to. So one line is bounded as a
  whole file read by `read` is, and a file larger than the memory limit reads under it.

**Declined:**

- **Reading the whole file at the call and holding its lines.** Its memory grows with the file, a
  `break` after the first match has already read all of it, and a file larger than the memory limit
  cannot be read at all.
- **Checking the whole file for UTF-8 before the first line.** It reads the file twice, or holds it.
  `Core\IO::readText` is the read that checks a whole file first.
- **A value that can be looped over twice.** It needs a second open of the file, which can give
  different lines, or the lines held. `Core\IO::lines` called again opens the file again.
- **A buffer size option.** 64 KiB covers a line of any usual length in one read, and a longer line
  grows the buffer.
- **Reading off the request core.** Every disk call runs on the core, and
  `rule:http-server/session-expiry-belongs-to-the-store`'s Declined list keeps a local-file call there
  until a measured program waits on it. A streamed read already splits the work into one read per
  64 KiB.
