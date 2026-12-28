Returns the one attribute of one kind attached to a class, a method, a property or a parameter. The
result is `null` when there is none.

An attribute is extra information that you write in front of code, such as `#[Cache(seconds: 300)]`.
You define it with `attribute`, for example `attribute Cache on method { seconds: int }`.

You write the attribute's name between `<` and `>` in the call, such as
`Core\Attributes::get<Cache>(Reports::monthly)`. Only attributes written as `#[Cache(…)]` match. Test
the result against `null` before you read a field of it.

The first argument is the name of a method without a call. `User::save` reads the attributes of the
method `save`. `User::constructor` reads the attributes of the class `User`. For a property or a
parameter, add its name as a second argument, as a string in quotes. With a variable there, the
result is `null`.

**Good to know:** if two attributes match, the call does not compile. Use `Core\Attributes::all` to
get both.

**The examples below** read the length limit of a parameter, the page size of a class and the cache
time of a method.
