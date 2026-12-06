`Core\Arr::contains` and `Core\Arr::keyOf` find a value in one lookup from the second search of an
unchanged array of 8 or more entries. The first search reads the entries in order, as a scan. A second
search of the same array, with no write between the two, builds a value index and looks the value up
in it, and every later search until the next write is one lookup. The program writes nothing for this
and sees nothing of it: the answers are the answers of a scan, and only the time differs.

**The second search builds it, never the first.** Building the index costs several times one scan, so
building at the first search would make every array that is searched once slower. Building at the
second means a program that searches an array once pays what it pays today, and a program that
searches it in a loop pays one build. The rule is deterministic: the same program with the same input
does the same work, so a timing is reproducible. The reference cards of `contains` and `keyOf` state
it.

- **The threshold is 8 entries.** Below it a scan is as fast as a lookup: the measured gain of a keyed
  lookup first passes 2x at 8 entries, the bar of
  `rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`. The threshold is a
  constant in `crates/nvs-runtime/src/array.rs`, not a setting.
- **The index is the equality of `contains`.** It hashes with `nvs_runtime::value_hash` and confirms a
  hit with `value_identical`, so `1` finds `1.0` exactly as a scan does
  (`rule:expressions/equality-semantics`). It maps each value to the slot of its first entry, so
  `keyOf` returns the first match as a scan does. A value identical to nothing, `NaN`, is not entered.
  Its seed is drawn per core, because a request chooses the values it searches for and stores.
- **Only an array whose values cannot change in place is indexed.** The array's tag word decides it
  (`rule:types/arrays`): an array that may hold an array, or that a nested write reached, is scanned.
  An inner array changed in place would otherwise leave the outer index wrong. An object compares by
  identity and a value class's instance cannot change, so an array of either is indexed.
- **One accessor hands out the table for writing, and it drops the index.** Every writer in
  `crates/nvs-runtime/src/array.rs` goes through it, and a test reads the file and fails on any other
  mutable borrow of the table. A writer that cannot use the accessor drops the index itself, and the
  test names it. An append adds its value to the index instead of dropping it, so a loop that appends
  each value it has not seen yet stays linear. A copy made for copy-on-write starts with no index and
  no searched bit.
- **The request pays for the index it builds.** The index is charged to the request that built it,
  under its memory cap, and is freed with the array. Where the request cannot afford it, the search
  scans, as the first search does, and nothing fails.
- **Only `contains` and `keyOf` read the index.** `difference`, `intersection` and `unique` build their
  own set for each call, because each reads every entry of its subject anyway.

**What it spends.** Per array, one pointer and one "searched once" bit in the header, beside the
table. Per indexed array, one slot number and one hash per entry, about 12 to 16 bytes each, charged
to the request and freed with the array. Per write, one test of that pointer. A constant array and
its index are built once per worker
(`rule:classes/a-constant-value-is-folded-when-the-program-compiles`).

**Declined:**

- **A warning on `Core\Arr::contains` that names `isset` over a keyed array.** Under 8 entries a keyed
  lookup gains 1.5x or less, and the compiler cannot see a list's size, so the warning would be wrong
  for most of the calls it names. The runtime makes the call fast instead.
- **Building the index at the first search.** It costs several times one scan, so every single check
  of an array would be slower.
- **An index on every array, kept from its first write.** Every append and every write of every array
  would pay for a lookup most arrays never serve.
- **A `Core\Set` class programs must choose.** A program would have to know in advance which arrays it
  searches, and every existing `contains` would stay slow. One more container type also widens the
  language surface for a speed the array can give by itself.
