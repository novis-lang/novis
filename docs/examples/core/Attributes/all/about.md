Returns every attribute of one kind attached to a class, a method, a property or a parameter.

An attribute is extra information that you write in front of code, such as `#[Tag(name: 'users')]`.
You define it with `attribute`, for example `attribute Tag on class { name: string }`.

You write the attribute's name between `<` and `>` in the call, such as
`Core\Attributes::all<Tag>(User::constructor)`. Only attributes written as `#[Tag(…)]` match. The
result is an array, in the order the attributes were written. It is empty when nothing matches.

The first argument says where to look. It is the name of a method without a call. `User::save` reads
the attributes of the method `save`. `User::constructor` reads the attributes of the class `User`. For
a property or a parameter, add its name as a second argument. Write that name as a string in quotes.
If you pass a variable as the second argument, the result is an empty array.

**Good to know:** Novis reads the attributes while it compiles your program, so this costs nothing
while the program runs. Use `Core\Attributes::get` when there is at most one attribute of this kind.

**The examples below** read several labels from one class, then the rules on one property, then the
permissions a method lists.
