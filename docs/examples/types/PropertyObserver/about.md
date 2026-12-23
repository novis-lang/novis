`PropertyObserver` is an interface. A class implements it to run code after every read and every write
of its own properties.

The class writes two methods:

- `onPropertyGet(string $name, mixed $value): void` runs after a read. `$value` is the value that the
  read returns.
- `onPropertySet(string $name, mixed $value): void` runs after a write. `$value` is the value that is
  stored now. If the property has a `set` hook, the hook runs first.

Both methods return `void`, so they cannot change the value. To check a write before the value is
stored, implement `PropertyGuard`.

**Good to know:** a write to a property inside `onPropertySet` calls `onPropertySet` again. Test
`$name` first, so that the calls end. A class that does not implement `PropertyObserver` does no extra
work on a read or a write.
