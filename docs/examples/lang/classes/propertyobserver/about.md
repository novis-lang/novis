A class can watch every read and every write of its own properties by implementing the interface
`PropertyObserver`.

You write two methods, `onPropertyGet` and `onPropertySet`. Novis calls them for every property the
class declares: public or private, with hooks or without, written in the constructor or later, and
declared by a subclass too. Each call gives you the property name and a value. `onPropertySet` gets the
value that was stored. A write to one element, such as
`$account->history[] = 5`, calls `onPropertySet` once with the whole array after the change.

Both methods return nothing, so they cannot change a value. If a method throws an error, the read or
the write throws it. The value of a write is already stored then.

`onPropertySet` runs also when the new value equals the old one. To see only real changes, implement
`PropertyChangeObserver`.

**Good to know:** writing a property inside one of these methods calls the method again. Test the
name first, or the program runs until the call stack is too deep.

**The examples below** show the two methods on a small class, how far one observer reaches, and a
record that knows when it needs saving.
