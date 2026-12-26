Type variables belong to declarations the compiler owns. A user class gets one narrow door onto
them: it may **implement a compiler-owned generic interface at a concrete type** —
`implements Iterator<User>`, `implements Iterable<int>` — fixing `T` at the declaration site, where
the argument is recorded on the class's signature and checked against every member body.

That is substitution of one concrete type into a known interface, and nothing more. A class may not
declare a type variable of its own, there is no inference, no variance, and no type-parameter scope
inside the class body. The door exists so a collection can be iterated
(`rule:iteration/two-interfaces`) without opening user-defined generics.

**A class has one type for both halves of an iteration pair.** A class may be an `Iterable` and an
`Iterator`, or a `KeyedIterable` and a `KeyedIterator`, only at the same arguments, written or
inherited. Anything else is `E1035`. An object carries no type arguments, so `$rows is Iterator<Row>`
over an `Iterable<Row>` tests the class alone, and one type for both keeps that answer right
(`rule:types/type-test`). An interface cannot give an argument to the interface it extends, so a class
that reaches one half that way and the other at a type is refused too. A read through such an interface
gives `mixed`, which drops `secret`, so a class that also has the same half at a `secret` type is
`E1035` as well.
