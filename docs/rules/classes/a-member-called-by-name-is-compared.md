`Core` calls a method that it found by its name only where the method's declaration fits the call.
A class may have a method named `toString`, `compareTo`, `toJson`, `fromJson` or `fromRow` and implement
no interface. The compiler then compared the method with nothing, and a compiled method reads each
argument at its declared type. So a method of another shape would read memory that is no argument.

The runtime compares the method before it calls it, and throws a `LogicError` that names it where one of
these does not hold:

- The method is `static` for `fromJson` and `fromRow`, and an instance method for the others.
- It has as many parameters as the call passes, none of them is `inout`, and each admits its argument.
- It returns no `secret`. The caller writes the result as ordinary text (`rule:security/secret-sinks-refuse`).
- `toString` gives a `string`, and `fromJson` and `fromRow` give an object of the class that was asked for.
- The parameter of `fromJson` is written `mixed`. The document comes from outside, and `mixed` is the type
  whose text stays `tainted` (`rule:security/taint-propagation`).

A walk by `Core` starts with `iterate()` only where the class implements `Iterable<T>`, or implements no
iterator interface and has an `iterate` that takes nothing. A class that implements `Iterator<T>` is its own
cursor, as it is in a `foreach` (`rule:iteration/two-interfaces`).

A member whose class the compiler proved to implement the interface is called with no second check: the
members of `Core\Router\Gate`, `Parses::format`, and the methods of a test class.

- **Memory:** none. A call that passes allocates nothing. It costs a few compares, and one class walk for
  each parameter of a class type.

**Declined:**
- **Requiring the interface.** A class with a fitting `toJson` or `toString` and no `implements` is a
  correct program, and the check of the declaration is enough to call it.
- **A compile error alone.** The compiler does not see the class of a value typed `mixed` or `object`.
