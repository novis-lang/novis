Adds a value to a heap. A heap keeps its values in order, so the smallest value is always ready to
take out.

A heap is also called a priority queue. `push` puts the new value in its right place, and this stays
fast even when the heap has many values. If you add the same value twice, the heap keeps both.

The comparator function you gave to `new Core\Heap` sets the order. Without one, objects that implement
`Comparable` are compared with their `compareTo` method. Numbers and strings have their normal order.

**In plain words:** a heap is like a pile of tasks where the most urgent task is always on top. You
can add a task at any time, and it goes to its right place in the pile.

**Good to know:** if two values cannot be compared, `push` throws a `RuntimeError`. Two objects of
different classes throw a `LogicError`, unless the heap has a comparator function.
