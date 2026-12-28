`extends` names one class. `extends A, B` is a syntax error. A class that is not declared is the
error `E0303`, and so is an interface after `extends`. A class that extends itself, directly or
through another class, is the error `E0305`.

When the parent has a constructor, every path through the subclass constructor must call
`parent::constructor(...)`. A call inside one `if` branch only is the error `E0410`. Code may run
before the call, and a second call runs the parent's constructor again. When the parent has no
constructor, the subclass does not call one, and `parent::constructor()` is the error `E0309`. A
subclass with no constructor uses the parent's constructor.

A subclass can use the parent's `public` and `protected` methods and properties. A `private` one
is the error `E0471` in the subclass. `parent::` in a class with no parent is `E0303`.
`parent::f()` runs the parent's method `f`. When the parent does not declare `f`, the grandparent's
method runs.

When a call leaves out an argument, the default value comes from the type of the variable before `->`.
For example, `B` extends `A`. `A` has `f(int $x = 1)`, and `B` replaces it with `f(int $x = 2)`. A call
`$a->f()` on a variable of type `A` uses `1`, even when the object in it is a `B`.

A method that replaces a parent's method must have the same type for each `inout` parameter. A wider
type is the error `E0404`, because the method can assign a new value to the variable of the caller.

A class that does not write every `abstract` method of its parent is the error `E0449`. An
`abstract` class that extends another one does not need to write them. `new` on an `abstract` class
or on an interface is the error `E0785`. `new static()` inside an `abstract` class compiles. For
example, the static method `make` of `Animal` contains `new static()`. Then `Dog::make()` makes a
`Dog`. `Animal::make()` throws a `LogicError`, because `Animal` is `abstract`. A method without a body in a class that is
not `abstract` is the error `E0786`, and so is an `abstract` method there. A method cannot be both
`abstract` and `final`: that is the error `E0106`.

An `abstract static` method has no body, so a call to it must reach a subclass. In a static
method, `self::title()` and `static::title()` both run the `title` of the class that the method was
called on. `Page::title()` on the
`abstract` class is the error `E0835`. Inside an anonymous function, `self` is always the class that
contains the function. So `self::title()` there is `E0835` too, when that class has no body for `title`.

A class that extends a `final` class is the error `E0783`. A method that replaces a `final` method
is the error `E0784`, also in a grandchild class. Other methods of the same class can be replaced as
usual.

`$x is T` is true for the object's own class, every parent class, and every interface they
implement. It is false for any other class, and false when `$x` is `null`. Inside the `if`, the
variable has the type `T`. The right side of `is` is a class name or a `class<T>` value. A `string`
there is the error `E0496`.

A `class<T>` value works in three places: `new $cls(...)`, `$cls::f(...)` and `$x is $cls`. A
`string` in any of them is the error `E0496`. `$obj->$name` with a string is the error `E0235`. A
static call through a `class<T>` value runs the subclass's method, and `static::` in it is that
subclass. `new $cls(...)` checks the arguments against the constructor of `T`, and `new static(...)`
against the constructor of the current class.

A subclass may have a constructor with other parameters. But `new $cls(...)` and `new static(...)` can
make an object of any subclass, so the arguments must fit each one. If one subclass has another number
of parameters or does not accept the same types, the `new` is the error `E0794`. For example,
`Formatter` needs one argument, and its subclass `Strict` needs two. Then `new $cls('a')` with a
`class<Formatter>` does not compile. Use a `class<Strict>` with two arguments, or change the
constructor of `Strict`.

Where a `class<T>` is expected, write a class as `Strict::class`, with no `as`. A class name in a
string needs `as class<T>`. A class name written in the code that is not a subclass of `T` is the
error `E0708`, with or without `as`.
