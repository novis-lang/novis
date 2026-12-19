Gives you the largest value in an array.

The values are compared in the order that `Core\Arr::sort` uses. Numbers are compared as numbers.
Strings are compared byte by byte, so `"9"` is larger than `"10"`.

Two values of different types, such as the number `0` and the string `"a"`, have no order. An array
with both throws an error. Objects are compared with their `compareTo` method. Two objects of
different classes throw a `LogicError`.

When several entries are equally large, the result is the first of them. Only the value is returned.
Use `Core\Arr::keyOf` when you also need its key. An empty array gives `null`.

**The examples below** show the largest number in a list, then the best score and the name of its
player. The last one computes the width of a column in a printed table.
