A class can run code each time the value of one of its properties changes. It implements the interface
`PropertyChangeObserver`.

You write one method, `onPropertyChanged`. Novis compares the old value and the new value with `==`
after each write. If they are not equal, it calls the method. The method gets the name of the property
and the value that is stored now.

A write to one element, such as `$article->tags["a"] = "new"`, compares only that element. A new key is
a change. Removing a key with `unset` is a change too. In each case the method gets the whole array.

If the method throws an error, the write throws that error. The new value is already stored then.

**Good to know:** a write inside the method calls it again if that write changes a value. To set a flag
such as `$unsaved` there, test the name first. Without the test, changing the flag back to `false`
calls the method, and the method sets it to `true` again.

**The examples below** show settings that know when they need saving, a line for each change, and
writes to single elements of an array.
