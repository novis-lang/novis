The graph copy is a recursive, cycle-safe traversal of a value's reachable structure producing a
result that shares no mutable heap state with its source. Shared substructure stays shared — two
properties pointing at one nested object still point at one object on the other side — and a cycle
terminates instead of recursing. It never runs a constructor, and no hook fires: the shape that
crosses is the class's own declared properties, every time.

It refuses what has no meaning on the other side, naming the offending value and its path. An `inout`
binding aliases a specific frame, and the checker refuses it at the copy site. Six refusals are facts
about an object's class:

- a callable's class, which captures a heap and a scope;
- a generator's state class, which is a suspended frame;
- a class holding a host handle, whose key indexes the sending side's table;
- every other class the compiler made, known by a `$` in its name, except an anonymous object's
  `$shape{…}` class, which is data;
- a class with a `secret` property, named by its first one (`rule:security/secret-crosses-no-boundary`);
- a class with no instances, `abstract` or an interface, whose name in a payload is forged, since no
  instance of it was ever encoded.

One function, `ClassDesc::refusal`, answers those six, and it takes the door that asks: a live copy,
a copy through bytes, or a reflective `construct` (`rule:security/reflection-enforces-visibility`).
Every door that makes or copies an instance by name calls it, so the doors cannot come to disagree
about a class. The bytes door also refuses a `Core` class that does not state the type of each slot,
because `decode` checks every slot it fills against a stated type
(`rule:classes/serialize-is-a-closed-format`). The live door admits it: it copies an object a `Core`
member made, so its slots already hold their types.

| Class | `decode` | Live crossing | `construct` | `forClass` |
|---|---|---|---|---|
| A class the program declares, the error tree included | made | crosses | made | described |
| The same with a `secret` property | refused | refused | made | described |
| An `abstract` class or an interface | refused | has no instance | refused | described |
| An anonymous object's class, `$shape{…}` | made | crosses | refused | `null` |
| A function value's class, a generator's state class | refused | refused | refused | `null` |
| Every other class the compiler made | refused | refused | refused | `null` |
| A `Core` class that holds a host handle | refused | refused | refused | `null` |
| A `Core` class that states its slot types | made, each slot checked | crosses | refused | `null` |
| Every other `Core` class | refused | crosses | refused | `null` |

Both copy directions call it: the walk for every object it copies or encodes, and the decoder for
every class a payload names. `encode` asks the bytes door, so it refuses what `decode` refuses, with
the same sentence. Declared types make most of that a compile-time refusal at the copy
site; the run-time check is what a `mixed` carrying one of them needs. An object whose class the
receiving side cannot resolve is refused by name, never stubbed.

A class value is the address of its class, and the address means something only in the compiled
unit that wrote it (`rule:types/class-reference`). The live door therefore writes the receiving
side's own class of the same name. When both sides are one unit, that is the same address, and the
check costs one pointer compare. When they are not, it costs the one name lookup the door already
makes per object. A name the receiving side does not declare is refused as an object of an unknown
class is. A class value carries no layout, so a same-named class of another unit is the answer, where
an object of that class is refused. A spawned script's answer comes back through the same door.

An immortal string has no count, so no reference to one keeps it alive: a literal's is in the data
section of the unit that wrote it, and a reload may free that unit while the receiving side still has the
copy. So the live door copies the bytes of an immortal string, whether it is a value or an array key, and
it never moves an array that has such a key. A key with a count is shared. **What it spends:** one string
per distinct immortal key of one copy, and a map written with literal keys is rebuilt where one with
counted keys moves.

Every bytes door refuses a class value at any depth, in an array or in a property, with "cannot store
a class. Convert it with `as string`": a payload outlives the unit, so the address could not be read
back. A store that writes its own format refuses it the same way inside its own walk.
`Core\Queue::push` refuses a class value anywhere in `$args`, one a `toJson` writes included, and a
database parameter refuses a class value with the same advice. `Core\Json::encode` writes the class's
name, because a program that encodes JSON asked for text.

One walk serves both carriers — arena-to-arena at the isolate boundary, and bytes through
`Core\Serialize` — so a rule added to it reaches both or neither. Two implementations that agree today
is the failure that costs.

The crossings are these, and each calls a public function of the graph module:

| Crossing | Carrier | Lands in |
|---|---|---|
| `Core\Serialize::encode` and `decode` | bytes | the program that decodes |
| the memory and the shared cache tier | bytes | the program that reads the entry |
| the session record | bytes | the request that starts the session |
| `spawn` in and out, on one core | live | the child, then the parent |
| `spawn` placed on another core | bytes | the child, then the parent |
| `Core\Socket::upgrade` and `Core\Sse::upgrade` | live | the connection |
| the test fixtures | live, or bytes across cores | the test |
| `Core\Topic::publish` | bytes, on one core and across cores | each subscriber |

Every door that lands a value takes the receiving side
(`rule:security/isolate-values-cross-by-copy`), and a test reads every shipped call of one and fails
on a call that names none. A second test drives a class of every refused kind through each public
function of the graph module, and one more drives a class of every row of the table above through
every door and compares each answer with its row. `Core\Queue::push` is not a crossing: it writes
`$args` as JSON, which names no class, and it refuses a class value as a store does.

**Declined:**
- **Keeping the sending unit alive for as long as the receiving side.** It saves the copy of a key. A
  connection that lives for hours would then keep the code of the request that opened it, and a loop
  that spawns many scripts would keep one unit for each.
- **A list of the suffixes the compiler gives the classes it makes.** A new lowering would have to
  remember to add its own. The `$` no declared class can hold already says it, and a `$shape{…}` is
  the one such class that is data.
- **A second bit telling an `abstract` class from an interface at run time.** It changes one word of
  a message, and both have no instances.
- **The `Core\` name prefix as the test for a `Core` class.** Six classes of the error tree have such
  a name and are rows of the program's own table, which `new` makes. The mark is set where
  `nvs_stdlib::instance` defines every `Core` descriptor.
- **Resolving an object's class by name at the live carrier.** An object keeps the descriptor it was
  built with, so the same class is the same address, and its layout is that class's. A copy that
  must change class is the bytes carrier. A class value is resolved by name, because it has no
  layout to keep.
- **Passing the sender's class table to the live carrier, to skip the lookup for a class value.**
  It threads one more argument through every caller of the copy to save one hash lookup per class
  value, and class values are rare in a copy.
