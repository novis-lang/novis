`Core\Session::setLongLived()` saves a value under a key in the session. A later request from the
same visitor reads it with `Core\Session::get()`.

A long-lived value is for a choice the visitor made, such as their language or cookie consent. It is
kept after the browser closes, for `[session] long_lived`, which is 180 days by default. Do not save
a login here. For a login, use `Core\Session::setShortLived()`.

The value can be a string, a number, a bool, `null`, an array or an object. A `tainted` value (text
from the request) does not compile. Compare it with the values you allow, and save your own value.

The value is saved when the request ends. If that fails, the visitor gets your error page with
status `500`.

The method throws a `LogicError` in a program that handles no request. It also throws one after the
response headers are sent, or when the value is a callable. If the session store (the server's
session data) cannot be opened, it throws a `RuntimeError`. If it cannot be reached, it throws an
`IOError`.

**The examples below** remember a language, a shopping cart, and a cookie consent.
