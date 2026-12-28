You can loop over a `Core` collection with `foreach`, as you loop over an array.

Four classes work this way. `Core\ObjectSet` gives you its elements in the order you added them.
`Core\ObjectMap` gives you its keys in the same order. Write `foreach ($map as var $key => var $value)`
to get each key with its value. `Core\Heap` is a collection that sorts its elements. It gives you its
elements in sorted order, by default the smallest first, and they stay in the heap. `Core\Task\Channel` is a queue between two tasks.
It gives you each value the other task sent, and the loop ends when that task calls `close`.

A loop over a set, a map or a heap uses a copy that is made when the loop starts. So your code may add
or remove elements inside the loop. Each change is made in the collection at once. The loop still gives you
the elements that were there at the start.

**The examples below** show a set and a map first, then a heap, then a channel between two tasks.
