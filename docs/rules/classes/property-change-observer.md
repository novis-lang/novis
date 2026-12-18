A class implementing the global interface `PropertyChangeObserver` has
`onPropertyChanged(string $name, mixed $value): void` called after every write that changed the value of
one of its properties, and after no other write. It is independent of `PropertyObserver`
(`rule:classes/property-observer`): a class implements either, both or neither. It runs last in
`rule:classes/property-observer-pipeline`, and `$value` is what `onPropertySet` gets: the committed value,
and the whole array for an element write.

A write is a change when the value before it and the value after it differ by the language's own `==`
(`rule:expressions/equality-semantics`), at the property's declared type. So an object is compared by
identity, an array by value, and a write of `NAN` is always a change. Each kind of write finds its old
value in its own way:

| write | it is a change when |
|---|---|
| a whole write | the slot's old value and the stored value differ |
| the first write of a slot with no value yet: a constructor's, a promoted parameter's, a `lateinit` property's | always |
| a write through a `set` hook | the backing slot's values before and after the hook differ, so a hook that stores nothing reports nothing |
| an element write, with a compound assignment, an increment and a `??=` that writes | the old element and the new one differ, or the key is new; an append is always a change |
| an element `unset` | the key existed |
| a write through `mixed` or `Core\Reflect` | as the same write compiled, decided on the object's own class |

Nothing runs for a `??=` whose target already has a value, a `static` property, an access inside the
property's own hooks, or a write that initializes a `lateinit` property while `initProperty` runs. These
are the boundaries every step of the pipeline has. An `inout` argument is refused
(`rule:statements/an-inout-argument-is-a-local`), because its write-back runs no step.

A body that writes its own class's properties calls itself again, with no re-entry guard. A write that
stores an equal value ends that recursion, so a body that sets an `$unsaved` flag ends with no test of
`$name`. A flag the class also clears needs the test: `$this->unsaved = false` is itself a change, and
the body would set the flag to `true` again.

- **Latency:** one comparison per write, in a class that implements the interface. An int, a float, a
  bool, an enum case and an object take one instruction. A string or an array compares the pointer and the
  length first, and scans only two different values of equal length. An element write pays one element
  read. A class that does not implement it pays nothing
  (`rule:classes/property-observer-costs-nothing-when-unused`).
- **Memory:** nothing per request, and nothing kept after the write. An element write compares elements,
  so it copies no array and keeps no old array alive.

**Declined:**
- **`onPropertySet` gets the old value as a third parameter.** An element write would have to keep the
  old whole array alive, so every element write in an observed class would copy the array, and a loop of
  appends would become quadratic.
- **The observer reports the change itself, as the guard does: the new element, the old element and the
  key path, with an `onPropertyUnset`.** It copies nothing, but every observer loses the whole array it
  gets and writes a third method.
- **`onPropertySet` gets a `bool $changed` parameter.** Every observer pays the comparison and adds the
  parameter, and most bodies start by returning when it is `false`.
- **`onPropertySet` runs only on a change.** An observer could then no longer see a write that stores an
  equal value. `onPropertySet` is every write, and `onPropertyChanged` is every change.
- **`onPropertyChanged` as a third method of `PropertyObserver`.** Every observer would write an empty
  method and pay the comparison. A class pays only for the contract it implements.
