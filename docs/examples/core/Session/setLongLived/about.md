`Core\Session::setLongLived()` saves a value under a key in the session. A later request from the
same visitor reads it with `Core\Session::get()`.

A long-lived value is for a choice the visitor made, such as their language or their cookie consent.
It is kept after the browser closes, for `[session] long_lived`, which is 180 days by default. Do not
save a login here. The visitor would stay signed in after closing the browser. For a login, use
`Core\Session::setShortLived()`.

A new value replaces the old value of the key, and the key becomes long-lived. The value can be a
string, a number, a bool, `null`, an array or an object.

The changed keys are saved when the request ends. If that save fails, the visitor gets your error
page with status `500`.

The method throws a `LogicError` for a callable, in a program that handles no request, and after the
response headers are sent. It throws a `RuntimeError` when the session store (where the server keeps
session data) cannot be opened. It throws an `IOError` when the store cannot be reached.

**The examples below** remember a language, keep a shopping cart, and keep a cookie consent after a
sign-out.
