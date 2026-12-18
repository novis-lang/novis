`PropertyChangeObserver` is an interface. A class implements it to run code after a write that changed
the value of one of its own properties.

The class writes one method, `onPropertyChanged(string $name, mixed $value): void`. `$name` is the name
of the property. `$value` is the value that is stored now. For a write to one element, `$value` is the
whole array.

Novis compares the old value with the new one. If `==` gives `true` for them, the method does not run.
The first write of a property that has no value yet is always a change.

If the method throws an error, the write throws it too. The new value is already stored then. To stop a
write before the value is stored, implement `PropertyGuard`. To run code on every read and every write,
implement `PropertyObserver`.

**Good to know:** a class that does not implement `PropertyChangeObserver` does no extra work on a
write.
