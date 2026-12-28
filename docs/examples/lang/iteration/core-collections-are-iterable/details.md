`Core\ObjectSet<T>`, `Core\Heap<T>` and `Core\Task\Channel<T>` are each an `Iterable<T>`.
`Core\ObjectMap<K, V>` is an `Iterable<K>` and a `KeyedIterable<K, V>`. So you can pass
an `ObjectSet<int>` to a parameter of the type `Iterable<int>`. A `KeyedIterable<K, V>` gives a key
and a value in each step.

A loop over a map with one variable, `foreach ($map as var $key)`, gives the keys. A loop with two
variables gives each key with its value. Over an `ObjectMap<Tag, int>`, `foreach ($map as var $tag => var $n)` gives `$tag` the
type `Tag` and `$n` the type `int`. If you write a type for a variable and it does not fit, the error
is `E0401`. A set, a heap and a channel have no keys, so a key variable over one is the error `E0444`.

A heap made with a compare function gives its elements in the order that function sets. A heap of
`Comparable` objects gives them in the order of `compareTo`.

You can loop over a set, a map and a heap many times. Each loop gives every element again.

A loop over a channel takes each value out of it. After `close`, the loop still gets every value that
was sent before, and then it ends. A second loop over the same closed channel gets no values.
