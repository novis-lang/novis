`mixed` is the one type Novis does not check. A `mixed` variable can contain a value of any type.

Input whose type is not known has the type `mixed`, such as the result of `Core\Json::decode`. Convert
each value to the type you need with `as`. If that is not possible, `as` throws an error. `is` tests
the type of the value and does not convert it: `$m is int` is `true` or `false`.

A `mixed` value is never converted to a narrower type for you. Passing one to a `string` parameter
does not compile until you write `as string`.

**Good to know:** an operation on a `mixed` value is slower than on a declared type. Convert the
value once, close to where it arrives.

**The examples below** read a page number, describe each field of a decoded JSON document, and
convert an order line. Example 04 uses `mixed` values directly. Example 05 does not compile.
