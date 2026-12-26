Operands are evaluated left to right, and a value an earlier operand read stays alive until its
consumer has used it, whatever a later operand does. `$this->s . $this->replace()` concatenates the
string `$this->s` had when it was read, even when `replace()` assigns a new string to `$this->s` and
the old one has no other owner.

A read of storage the frame does not own is **borrowed**: it costs no reference count. The lowering
gives it a reference of its own only when an operand lowered after it, and before its consumer uses
it, can free it. One function in the lowering lowers every operand, given the expressions that follow
it, and the consumer names its site from one closed list, so no consumer judges a read alone.

**Whether a later operand can free a read is syntactic, in two halves.** Both halves are one
exhaustive match over the expression kinds with no catch-all arm, so a new expression kind does not
compile until it is judged.

- **A read through a property or a static property** is shared storage: any call, hook or
  destructor can replace it. It is held when any later operand is something other than a literal or a
  bare local read.
- **A read of a bare local, or of an element chain rooted at a local with no property in it,** is
  storage only this frame writes. It is held when a later operand writes that local: an
  assignment, a compound assignment, `++` or `--`, a destructuring target, or an `inout` argument.
  It is held too when a later operand that is not a literal or a bare local read names the local
  anywhere inside it. The ownership pass moves a local passed by value, spread, joined or handed to
  a `Core` member when nothing reads it again, so the callee can free the array the earlier operand
  read from: `"v=" . $a["k"] . f($a)` holds `$a["k"]`. Two
  locals bound to one value, as in `$b = $a`, count as one name there, because the pass moves the value and not
  the name. The scan reads the source text, so a closure
  that captures the local and an interpolated hole count too.

**A store is the same rule, with its target's parts as the earlier operands.** For `$a->b->c = e`,
`$o->s .= e`, `$o->arr[k] = e`, `$o->arr[] = e` and `$m[$o->key] = e`, the receiver of the slot
written and every key are evaluated first, left to right, and held while the later keys and `e` run
when one of them can free them. Then `e` runs, and only then is the slot read and written. So a
property store writes the object its receiver named before `e` ran, and a compound store reads and
writes that same object. A compound store evaluates its target's receiver and keys once: `$a[$o->key] += f()`
reads and writes the element that `$o->key` named before `f()` ran. A part of the target that is a plain read is
lowered a second time for the write only where no code that ran since can change it. An element store reads the array after `e`, so it writes into the array the
property holds when the store runs, as PHP does. The order of side effects does not change. A
`.=` or self-concatenation that hands a string local's buffer on takes the general store whenever
`e` writes that local.

**A conversion that runs code is a later operand too.** The syntactic test calls a bare `$o` inert,
but converting an object to a string runs its `toString`, which can replace the storage an earlier
piece borrowed. So every join — `.`, an interpolated string, an html template and a
`Core\Str::format` argument — asks, once a piece is lowered and before it is converted, whether its
conversion can run code: an `object` without a `Core` renderer, or a union. When it can, each
borrowed piece read before it is retained and staged. An html template hole is held against the
holes after it, as an interpolated hole is. A rendered `Core\Str::format` judges each argument
against the arguments after it, and when any argument's rendering can run code, every argument
still borrowed is retained and staged before the first rendering. The compiled `toString` call
already retains its own receiver for the callee. A `.=` asks it of its right side before that side is
lowered, and then holds the target's receiver and every key, a new key included, because `toString` can
throw.

**A type test and a destructuring are consumers too.** The subject of `$x is $cls` is held while the class
side runs. A test against a shape reads each field through its `get` hook, so its subject, and the operand of
a shape conversion, is held for the whole walk, and a new one is released when a hook throws. The array a
destructuring takes apart is held when a key at any depth can replace it. An erased property store holds
the value it stores when the assignment's own value is used, because a `set` hook can free it.

**A guarded store holds what it borrowed before the guard runs.** A property guard is program code,
so it can free the value being stored or the array being written. A property store makes the retain
it owes a borrowed value before the guard instead of after it, which costs nothing more. A guarded
element store retains and stages its root array and each borrowed key before the guard; a key's
retain is the reference the array keeps, so it is not made twice. After the guard the store reads
the root property again and releases the held array, so it writes into the array the property has
once the guard returns, and an unchanged array is not copied. The object that has the property is the one
the target named, so its receiver is held across the guard. A covariant check runs no program
code and needs no hold.

**A read that runs code after it has its value takes a reference of its own.** `onPropertyGet` can replace
the property it is told about, so an observed read retains the value before the observer runs, and its
consumer owns it as it owns a call's result. A read of a slot that may have no value yet can run
`initProperty`, so it is a later operand that runs code. That call can also replace the read's own
receiver. So a receiver read from a property, a static property or an element of one is held until the
value is read, and the value takes a reference of its own. An element store or `unset` whose root may have no
value yet holds its receiver, its borrowed keys and its borrowed value across that read. A receiver on the way to a written slot that a
`get` hook or an observed read gives is read once and held until the write is done.

**What a `Core` member runs is a later operand of its own arguments.** A `Core` member borrows its receiver
and its arguments. A callback it calls, a `toString`, or another task that runs while it waits can replace
the property one was read from, and the callback itself is one of them. So each argument read from shared
storage is held until the member returns, the last one and a sole one too. `spawn script`, a route link and
an extension's method are judged the same way. `PLAIN_MEMBERS` in `crates/nvs-stdlib/src/registry.rs` is the
closed list of members that run no program code and never suspend, and their arguments are judged against
the later arguments alone. A new member is held until somebody reads its implementation and adds it. A
missing row costs one pair, and a wrong row is a use after free.

A held object still changes in place, so a member that runs program code between two reads of one object's
fields holds each value it took from them. `Core\Task::all` holds each function of its argument that way.
`Core\Json::encode` holds each array and object it is inside from the first `toJson` under it until the
encoder leaves it, because it reads the next entry after that `toJson` returned.

**A call through a callable reads nothing of the callable after its body ran.** The body can replace the property
the callable was read from, and the callee releases the reference the call gave it. So the class that names the
call in a trace is read before the call, and a class lives as long as its compiled program.

**A `Core` walk holds its source while it reads one element.** The source's `advance()` may read the same walk
to its end, which releases the source before its `current()` runs.

**A spread runs code when it replaces an entry.** In `["k" => $x, ...$this->rows]` the copy may replace the entry
at `k`, and the release of the old value may run the `finally` of a generator. So the subject of a `...` is
held where an earlier entry has a key or is a spread. A spread that comes first, or after entries with no
key alone, replaces nothing and stays a borrow.

**The object of an `inout` property is held until the value is written back.** A later argument, the callee
or an earlier write-back can replace the variable or property it was read from. `$this` needs no hold.

So `$this->a . $this->b` and `$s[0] . f($x)` cost nothing more. Where a form might write a local in a
way the scan cannot see, the local is judged as shared storage, at one more pair per operand.

**What it spends:** one non-atomic increment and one decrement per held operand, per evaluation, on
the request path. Nothing in memory: the reference lives on the frame's temporaries stack, which
every normal exit and every landing block already releases. A compound store pays one pair per `string` key, and
an element store one per receiver, that later code can replace; an `int` key costs nothing. A call of a `Core` member that is not on
`PLAIN_MEMBERS` pays one pair per argument, and one for its receiver, that it reads from shared storage. A
literal, a local and a new value pay nothing. A join pays one pair per
borrowed piece before an `object` or union piece. A rendered format pays one pair per borrowed
argument where a later one can free it. A guarded element store pays one pair on its root and one
field load. An element read pays one pair when a later operand passes its local on. An observed read of a refcounted
property pays one pair, and so does each `inout` property whose object is not `$this`. A read of a slot that may
have no value yet pays one pair on a shared receiver and one on its value. A test of a shared value against a
shape pays one pair. A guarded property store pays one pair on a shared receiver. A spread of shared storage after a keyed entry or another spread pays one pair, and
`Core\Task::all` one per function. `Core\Json::encode` pays one pair per container around a `toJson` and one per
object that has one. A `Core` walk over an object pays one pair per element.

**Declined:**
- **Retaining every property read.** It pays the pair on every `$this->x` operand, the most common
  operand in a method body, to cover the rare one followed by code that replaces it.
- **A fix written consumer by consumer.** Each consumer judging its own operands is how the gap
  opened, and it leaves the next consumer open.
- **Teaching the ownership pass which instructions borrow from which value, and refusing the move.**
  Every instruction added later would have to be listed there, and a missing row is a use after
  free. The lowering already asks one question at every operand site, so the moved local is judged
  there.
- **A retain inside each `Core` helper that calls back.** About 60 helpers need it, and the next one written
  without it is a use after free that no check finds.
- **A list of the members that do run code.** A new member that is not on it is a use after free. Missing
  from `PLAIN_MEMBERS`, it only pays a pair it does not need.
- **Holding a guarded element store's root alone,** which writes into an array the guard replaced,
  and **keeping the hold through the write,** which copies the array on every guarded store.
