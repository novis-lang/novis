A default value is not a write, so it does not call `onPropertyChanged`. The first write of a property
that has no value yet is always a change. This includes a write in the constructor and a constructor
parameter that declares a property. A `static` property never calls the method.

An array is compared by its content. Another object is a change, even when its properties are equal to
those of the old object. A `Core\Time` value, such as a `Duration`, is compared by its value. `NAN` (the float that is not a number) is not equal to itself, so writing it is
always a change.

For a property with a `set` hook, Novis compares the stored value before and after the hook. A hook that
stores an equal value, or stores nothing, does not call the method.

`$p->tags[] = 'x'` adds a key, so it is always a change. An `unset` of a key that does not exist is not
a change. When `$p->name` already has a value, `$p->name ??= 'x'` writes nothing and does not call the
method.

A class can implement `PropertyObserver` too. `onPropertySet` then runs first, on every write. If it
throws an error, `onPropertyChanged` does not run.

A property of a class that implements `PropertyChangeObserver` cannot be passed to an `inout`
parameter. This is the error `E0439`. Read the property into a variable and pass the variable. Then
assign the variable to the property.

`$value` has the type `mixed`. To use it as an `int`, test it first with `$value is int`.
