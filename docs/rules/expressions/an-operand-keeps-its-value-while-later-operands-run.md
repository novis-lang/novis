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
  read from: `"v=" . $a["k"] . f($a)` holds `$a["k"]`. The scan reads the source text, so a closure
  that captures the local and an interpolated hole count too.

**A store is the same rule, with its target's parts as the earlier operands.** For `$a->b->c = e`,
`$o->s .= e`, `$o->arr[k] = e`, `$o->arr[] = e` and `$m[$o->key] = e`, the receiver of the slot
written and every key are evaluated first, left to right, and held while the later keys and `e` run
when one of them can free them. Then `e` runs, and only then is the slot read and written. So a
property store writes the object its receiver named before `e` ran, and a compound store reads and
writes that same object. An element store reads the array after `e`, so it writes into the array the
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
once the guard returns, and an unchanged array is not copied. A covariant check runs no program
code and needs no hold.

**A read that runs code after it has its value takes a reference of its own.** `onPropertyGet` can replace
the property it is told about, so an observed read retains the value before the observer runs, and its
consumer owns it as it owns a call's result. A read of a slot that may have no value yet can run
`initProperty`, so it is a later operand that runs code. That call can also replace the read's own
receiver. So a receiver read from a property, a static property or an element of one is held until the
value is read, and the value takes a reference of its own. An element store or `unset` whose root may have no
value yet holds its receiver, its borrowed keys and its borrowed value across that read. A receiver on the way to a written slot that a
`get` hook or an observed read gives is read once and held until the write is done.

**The object of an `inout` property is held until the value is written back.** A later argument, the callee
or an earlier write-back can replace the variable or property it was read from. `$this` needs no hold.

So `$this->a . $this->b` and `$s[0] . f($x)` cost nothing more. Where a form might write a local in a
way the scan cannot see, the local is judged as shared storage, at one more pair per operand.

**What it spends:** one non-atomic increment and one decrement per held operand, per evaluation, on
the request path. Nothing in memory: the reference lives on the frame's temporaries stack, which
every normal exit and every landing block already releases. A `Core` member that suspends is covered
by the same hold, because the caller's hold lasts until the member returns. A join pays one pair per
borrowed piece before an `object` or union piece. A rendered format pays one pair per borrowed
argument where a later one can free it. A guarded element store pays one pair on its root and one
field load. An element read pays one pair when a later operand passes its local on. An observed read of a refcounted
property pays one pair, and so does each `inout` property whose object is not `$this`. A read of a slot that may
have no value yet pays one pair on a shared receiver and one on its value. A test of a shared value against a
shape pays one pair.

**Declined:**
- **Retaining every property read.** It pays the pair on every `$this->x` operand, the most common
  operand in a method body, to cover the rare one followed by code that replaces it.
- **A fix written consumer by consumer.** Each consumer judging its own operands is how the gap
  opened, and it leaves the next consumer open.
- **Teaching the ownership pass which instructions borrow from which value, and refusing the move.**
  Every instruction added later would have to be listed there, and a missing row is a use after
  free. The lowering already asks one question at every operand site, so the moved local is judged
  there.
- **Holding a guarded element store's root alone,** which writes into an array the guard replaced,
  and **keeping the hold through the write,** which copies the array on every guarded store.
