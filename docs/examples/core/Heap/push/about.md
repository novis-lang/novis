Adds a value to a heap. A heap keeps its values in order, so the smallest value is always ready to
take out.

A heap is also called a priority queue. `push` is fast even when the heap has many values. If you add
the same value twice, the heap keeps both.

You can give `new Core\Heap` a comparator: a function that compares two values and sets the order.
Without one, objects that implement `Comparable` are compared with their `compareTo` method. Numbers
and strings have their normal order.

**For example,** a heap can contain tasks, each with a priority number. You can add a task at any time,
and the task with the smallest number is always the next one to take out.

**Good to know:** if two values cannot be compared, `push` throws a `RuntimeError`. Two objects of
different classes throw a `LogicError`, unless the heap has a comparator function.
