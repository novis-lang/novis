`Core\Session::setShortLived()` saves a value under a key in the session. A later request from the
same visitor reads it with `Core\Session::get()`.

A short-lived value is for a login. It is deleted when the visitor closes the browser, or sends no
request for `[session] short_lived`, which is 2 hours by default. For a choice the visitor should
keep, such as their language, use `Core\Session::setLongLived()`.

The value can be a string, a number, a bool, `null`, an array or an object. A `tainted` value (text
from the request) does not compile. Compare it with the values you allow, and save your own value.

The value is saved when the request ends. If that fails, the visitor gets your error page with
status `500`.

The method throws a `LogicError` in a program that handles no request. It also throws one after the
response headers are sent, or when the value is a callable. If the session store (the server's
session data) cannot be opened, it throws a `RuntimeError`. If it cannot be reached, it throws an
`IOError`.

**The examples below** save a value, replace it, and delete it with a sign-out.
