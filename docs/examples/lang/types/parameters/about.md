A method lists the values it needs as parameters. A value that a call gives for a parameter is an
argument.

Each parameter has a type and a name. A parameter with a default can be left out by the caller. The
default can be a value, a class constant, or an enum case. The last parameter can be
variadic: it collects the remaining arguments into a list. At the call, you can write an argument
with its parameter's name in front of it, as in `book(day: "Friday")`. This way you can leave out
any parameter with a default. Arguments without a name come first.

When a method returns, the caller's variable gets the last value of an `inout` parameter. You also
write `inout` in front of the argument, so you can see at the call what can change. A method can
pass its own `inout` parameter to another method in the same way.

**Good to know:** a call can use the name of a parameter. If you rename the parameter, a call with the
old name no longer compiles.

**The last example** leaves out `inout` at the call, so it does not compile.
