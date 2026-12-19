The operators `<`, `>`, `<=`, `>=` and `<=>` need a class that implements `Comparable`. For objects of
any other class, they are the error `E0411`. A class that implements `Comparable` and has no
`compareTo` method is the error `E0449`.

Both sides must have the same class. Two objects of different classes are the error `E0411`, even
when both classes implement `Comparable`. This includes a subclass and its parent class. An object
compared with a number is `E0411` too. A variable that can be `null`, such as one of type `?Version`,
is also `E0411`. Check that it is not `null` first.

Sometimes the compiler does not know the class of an object, for example when its type is
`Comparable`. Then Novis checks the two classes when the program runs. If they are different, the
comparison throws a `LogicError`. `Core\Arr::sort`, `Core\Arr::min`, `Core\Math::min` and
`Core\Heap` do the same. To sort objects of different classes, give `Core\Arr::sort` a `comparator`.

Each operator calls `compareTo` once. If `compareTo` throws an error, the comparison throws that
error.

`==` does not call `compareTo`. For objects of your own class, `$a == $b` is `true` only when both
variables are the same object. Six `Core\Time` classes, such as `Date` and `Duration`, are compared by
their value.
