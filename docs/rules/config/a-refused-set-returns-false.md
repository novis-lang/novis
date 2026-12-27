A `Core\Config::set` that the changeability class or a ceiling refuses **returns `false` and leaves
the value in force untouched**. It is never clamped to the ceiling: silently running with a different
number than the one requested is harder to diagnose than a false return.

Every refusal answers the same way — a `System` directive whatever the value, a `RuntimeTighten`
widening, a `Runtime` value above `[limits.hard]`, a value that does not spell the unit its
directive takes, a value past the length bound below, a name no directive governs — and none of them
throws, so a program cannot catch a refusal and cannot tell one reason from another by its answer.
What it can rely on is that after a `false` nothing about the request's configuration moved.

**A value has a length bound, checked before the first copy.** A quantity has at most 64 bytes
(`nvs_config::value::QUANTITY_BYTES`), in a file too. Every other value has at most 16 KiB
(`nvs_config::request::VALUE_BYTES`). Zeros before a number and spaces around it do not change it, so
a text of many megabytes would otherwise be a valid size. `set`, `get`, the `limits` of
`Core\Queue::push` and a `spawn script` each copy the text, and none of those copies asks the memory
limit. The bound makes them all small. It costs a program a list of origins or a policy past 16 KiB,
which it can still write in `nvs.toml`.

The accepted half is the other assertion: a set below the ceiling does not merely echo back through
`get`, it **takes effect** — a raised `memory` moves the ceiling the runtime enforces for the rest of
that request (`rule:errors/on-limit`).

**Declined:**
- **An ask of the memory limit in front of each copy.** Every reader of the overlay would have to
  remember it, and a list of short origins takes about 20 times its text.
