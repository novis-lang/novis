Any operation combining a tainted operand with an untainted one — concatenation, interpolation, a
string member, an array of scalars — produces a tainted result. This is the poisoned shape the type
system already uses on other axes, applied to a new one, and `secret` poisons independently beside it
(`rule:security/secret-propagation`).

**An encoder's result carries the text it encodes.** `Core\Json::encode` and `Core\Serialize::encode`
write every string of the value they walk into their result — JSON escaping leaves a `'` where it was,
and `decode` rebuilds every object of the graph — so the result is `tainted string` or `tainted bytes`
when the value carries outside text anywhere:
a tainted atom, or `mixed`, `object`, `iterable` or an unresolved type parameter, at any depth of an
array, a shape or an object's properties. An object is read through every class it can be at run
time, the declared class and each concrete class extending or implementing it. A value that provably
carries none — an `array<int>`, a shape or an object whose fields are all clean, an array literal of
the program's own values — encodes to the plain type. `Core\Uri::buildQuery` and
`Core\Uri::withQueryParameter` percent-encode every byte that is not safe in a URL, as `encodeFormValue`
does, and answer the plain type for that launderer's reason. `Core\Str::format` and `Core\Bytes::pack`
are encoders of their variadic arguments by the same rule: the template is a sink, and a `%s` filled
from outside text makes the result `tainted`.

**No `Core` signature loses a mark.** `crates/nvs-stdlib/tests/taint_signatures.rs` reads every row,
and fails naming each member that answers a plain `string` or `bytes`, or hands its callback one,
while a parameter could carry outside text the row does not classify: an array, `mixed`, `object` or a
type variable. Its allow list is the encoders above and the launderers
(`rule:security/launderers-are-sink-named`), each with the rule that makes it one.

**Text out of `mixed` is `tainted`.** `mixed` is where request input lands and the qualifier cannot be
written on it (`rule:security/tainted-qualifier`), so every way text leaves it adds the bit: `as string`
and `as ?string` answer `tainted string` and `?tainted string`, `as bytes` answers `tainted bytes`,
`as array<string>` answers `array<tainted string>`, `as secret string` answers `secret tainted string`,
and a `.` or an interpolation with a `mixed` operand is tainted. `$m is string` narrows `$m` to
`tainted string` on the true edge, and over a `mixed` subject `is tainted {…}` and `is tainted string`
are admitted. The same holds for an `array<mixed>` operand and for a union with a `mixed` member.
One exception: a union's `array<mixed>` arm adds nothing to an `as` whose target holds no array,
because `as` never turns an array into a scalar (`rule:types/conversion`). So
`Core\Config::setting`'s `?(string|int|float|bool|array<mixed>)` converts `as string` to a plain
`string`, and `as array<string>` still answers `array<tainted string>`.
So a member that answers `mixed` or `array<mixed>` accepts `tainted` text where its parameter is
contagious: `Core\Json::decode` of a `tainted string` answers `mixed`, and the mark is on each
string read out of it.
**The keys of such a value are outside text too**: a `foreach` key over a `mixed` or `iterable`
subject, or over an array whose element type carries `tainted` or `mixed` anywhere — `queryParameters`,
`formFields`, `headers()`, a decoded `array<mixed>` — is `tainted string`, because an array's type says
nothing of its keys and its elements are the evidence of where it was filled. A `Core\Arr` member that
returns a key, or hands one to its callback, follows the same test: `keys`, `firstKey`, `lastKey`,
`keyOf` and `findKey` over such an array answer `tainted string`, and so does the `$key` of a `map`,
`filter` or `reduce` callback. Every member that fills
an array from outside answers one with such elements, so the element type covers members not yet
written too. An array the program fills with tainted values under its own literal keys over-taints,
which is the safe direction: write `tainted string $k`, and bind or escape the key where it reaches a
sink. A `KeyedIterable<K, V>` key binds its `K` as written, so a `Core\ObjectMap<tainted string, V>`
key binds `tainted string` and a plain `string` key there is refused the same way
(`rule:iteration/keyed-interfaces`).
**Elements with no text show nothing, so the key says it: `array<tainted string, int>`.** An `as` and an
`is` over a value whose keys can come from outside give that type for `array<int>`, and so does each
`Core` member that copies an argument's keys (`KEEPS_KEYS` and `COPIES_KEYS` in
`crates/nvs-stdlib/src/arr.rs`). It takes every string-keyed array, and it does not fit a plain
`array<int>` (`E0401`). A `Core` parameter takes it where the row writes an array. `Core\Arr::values`
numbers the values and gives the plain `array<int>`. Where the element type is `tainted` or `mixed`, the
two forms are one type. A shape target of `as` or `is` gets that key in each field: over an object whose
`ids` is `mixed`, `$o as {ids: array<int>}` has the field `array<tainted string, int>`. The field of that name in
the operand decides, and a field the operand does not declare counts as outside.

**A decoder copies no key from its document.** `Core\Json::decodeAs`, `Core\Request::jsonAs`,
`Core\Arr::shapeAs` and the other typed decoders fill an `array<T>` only from a list and number it from 0. A JSON
object there is a `ParseError`, at every depth. So `array<int>` in a decoded class or shape has the program's
own keys, and needs no `tainted string`
(`tests/conformance/core/a-decoder-fills-an-array-only-from-a-list.nvst`). A document's keys are read through an
`array<mixed>` field. Declined: asking `array<tainted string, T>` of each such field, which refuses correct
programs for keys no document can reach.

An object's fields are read the same way: a shape target of `as` or `is` over a class takes each text field from the field of
that name, so a field that is `mixed`, `object` or tainted, or one the class does not declare and only
a subclass could, counts as outside text. Where the text would land in a type the program *wrote* — a
shape target of `as` or `is` over a `mixed` or `object` operand or over such an object, or a `foreach`
key or value binding — the qualifier is never added behind the declaration: a field or binding written
without `tainted` is a diagnostic asking for `tainted {…}` or `tainted string` (`E0851`), and a `var`
key takes `tainted string` itself. `object` counts with `mixed` for a shape target because its fields
are as untyped as `mixed`'s, so `$m as object` is no step round the rule. A shape target whose
qualified fields are all `tainted` is admitted by `as`, and over an unchecked subject by `is`, and is
tested with the qualifier erased; a `secret` field stays refused. A literal that was stored in `mixed`
and is genuinely trusted, or the text of a `Stringable` object pulled out of one, is recovered with
`rule:security/assert-trusted`, or with the sink's own launderer.

**Text out of a plain `object` or an `iterable` is `tainted`,** as text out of `mixed` is. `$o as string`,
`"{$o}"`, a `.` and `$i as array<string>` all give a tainted result, because neither type names what is in
the value. A `Core\Ldap\Filter` made from a request is an `object` too.

**Text out of a type variable is `tainted`.** The body of an `extend` block on a generic `Core` class is
compiled once for every type argument, so `"{$v}"` over a `V $v` can be a visitor's text.

**A type variable is no evidence that keys read back tainted.** The body reads the keys of an `array<V>` as
`tainted string`, because a call can put `tainted string` in for `V`. A caller with `V` as `int` reads the same
array as `array<int>`, with plain keys. So a key from outside enters no `array<V>`, an
`array<tainted string, V>` is not an `array<V>`, and the type keeps its written key
(`tests/conformance/reject/a-key-from-outside-stays-tainted-through-a-type-variable.nvst`). A `Core\Arr` member that
copies the keys of an `array<V>` into elements of the type `V`, such as `reverse`, still gives an `array<V>`. It costs
a loop that copies such keys itself: its result is written `array<tainted string, V>`.

**A method reference to an encoder returns `tainted` text.** A call through a `callable` has only the
reference's type. So a reference whose `mixed` parameter goes into its result is typed with the mark:
`Core\Json::encode` is `callable(mixed): tainted string`. A program that encodes its own values with
`Core\Arr::map` writes an anonymous function, whose argument has a type.
(`tests/conformance/reject/a-method-reference-to-an-encoder-gives-tainted-text.nvst`)

**A key from outside enters only an array whose keys read back tainted.** Since the element type is
the only evidence, `$m[$key] = …` with a `tainted` key into an array whose element type carries
neither `tainted` nor `mixed` is `E0401` at the key. So are `??=`, every compound write, a nested
level such as `$m[$key]["n"] = …`, and a literal's `[$key => …]` against its declared or inferred type.
A literal written as an argument is checked against the type it takes there, whatever the parameter
expects: at a `mixed` parameter it is an `array<mixed>`, whose keys read back tainted, so the key is
taken. **A `mixed` key is refused in the same places**, and so is one of a type variable, because text out of either is
`tainted`. The program converts it, as in `$m[$key as int]`, or gives the array tainted keys
(`tests/conformance/reject/a-key-out-of-mixed-cannot-enter-an-array-whose-keys-read-back-plain.nvst`).
One function in the checker asks the question at every one of these positions, and it asks
`rule:security/secret-qualifier`'s key question first.

**A `Core` member that turns values into keys says so on the position they come from.** The member
table marks that position with `CoreTy::Keys`: the elements of `flip`, `fillKeys` and
`fromKeysAndValues`' keys, `groupCounts`' elements and its `by` result, `mapKeys`' and `groupBy`'s callback
result, and the rows `column`'s `indexBy` names a cell of. The checker sends what reaches it through
the same key function, so a `secret` value there is `E0896`. It does so once the arguments reported
nothing. The array the keys enter is the call's answer, after the call binds its type variables and
any contagious argument marks it. So a `tainted` value enters only an answer whose keys read back
tainted, the rule every other key position follows. `column` with `indexBy` over
`array<array<tainted string>>` compiles, since it gives `array<tainted string>`. `groupCounts` over
`array<tainted string>` or `array<mixed>` does not, since it gives `array<uint>`, and the program checks its values first
or writes `Core\Taint::assertTrusted`. With `by`, the function's result is the key and the elements are not. `mapKeys`' and `groupBy`'s callback types already refuse a
`tainted` result. `flip`, `fillKeys` and `fromKeysAndValues` refuse a `tainted` key by their plain
`int|uint|string` element type. `column` without `indexBy` keys by
position and takes `secret` cells. `crates/nvs-stdlib/tests/taint_signatures.rs` reads every member
that returns an array, and fails naming one with no mark and no answer in its `KEYS_FROM` list:
positions, an array argument's own keys, or keys read out of text the member parses. A bare
`callable` at `groupCounts`' `by` has no known result, so it is not checked. The mark costs compile time
only.

`unset` adds no key and is not checked. The cost is an update to a key already there, such as a count
per status read from a row: the checker cannot see that the key exists, so the program compares the
text with its own keys and writes through the matching one, or passes the key through
`rule:security/assert-trusted`.

The rule sits at the one boundary every `mixed` source shares — `Core\Request::json`,
`Core\Script::arguments`, `Core\Session::get`, `Core\Json::decode`, `Core\Cache::get`, a row's `get`,
`Core\Serialize::decode`, `Core\Uri::queryParameter`, a socket's or event stream's `value` — so it
covers members not yet written as well.

A checked `as` conversion to a type that already throws on a malformed shape — `as uint`, `as int`,
`as float`, `as bool`, an enum's backing type, a set of allowed values — **removes the qualifier on
success**, from a tainted operand and from a `mixed` one alike. No new syntax is needed: a value that
survived the check has had its shape proven, which is what laundering means for a non-string type.
`as ?T` decides the qualifier by exactly this rule and launders nothing of its own
(`rule:expressions/conversion-keeps-qualifiers`).

`bytes as string` and `string as bytes` **preserve** the qualifier in either direction, and so does a
conversion out of a `?tainted string` or an `array<tainted string>`. UTF-8 validity says nothing about
whether the content is safe for a given sink, and a conversion that laundered here would be a one-word
bypass of every rule below. All of it is decided while checking: no tag at run time, nothing on the
request path.

**Clean is the proof, and tainted is the default.** Every walk that asks whether a value can carry
outside text reads one classifier, `text_class` in `crates/nvs-types/src/expr/quals.rs`. It names
every type with no catch-all arm: a type is clean text, tainted text, no text, or it holds the types
of its elements, fields, members or type arguments. A walk that sets the bit counts tainted and steps
into what a type holds. A `Core` class carries no text of its own only when the registry declares it,
because its text leaves only through its members' rows. A source of request bytes, such as
`Core\Request\Part`, is tainted, and a `Core` name no row declares is tainted too. So a type added
later does not compile until its class is decided, and a walk never answers clean for a type it
forgot.

- **Memory:** none. The qualifier is erased before codegen; the cost is compile time, one walk of the
  operand's type per conversion, `.`, interpolation and type test, one walk of the subject's element
  type per `foreach` with a key, and one property lookup per text field of a shape target over an
  object.

**Declined:**
- **Typed request accessors as the only fix.** They leave `json()`, `Core\Script::arguments`,
  `Core\Session::get`, `Core\Cache::get` and a row's `get` open, and every later member answering
  `mixed` would reopen the gap.
- **A hidden, source-marked `mixed`** carrying an invisible "came from outside" bit. It is lost at the
  first `mixed` parameter or property, it cannot be written in a declaration, and `tainted mixed` is
  refused for the same reason (`rule:security/tainted-qualifier`).
- **A run-time check that an `array<int>` from outside has only number keys.** The keys would then be
  clean with no new type, but `is array<int>` would be false for a map of whole numbers.
- **Letting a `tainted` key through when it updates a key that is already there.** Whether it is
  there is a run-time fact, so the checker would have to trust an `Core\Arr::hasKey` test that the
  next statement can invalidate.
- **Tainting a written shape target or binding without `tainted` written.** The declaration would then
  understate the value, and a type that is not what it says is worse than a long one.
- **Refusing `as string` out of `mixed` outright.** It leaves no way to read text from a request at
  all, and the tainted result is exactly what a sink needs to see.
