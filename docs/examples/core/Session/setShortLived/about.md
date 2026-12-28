`Core\Session::setShortLived()` saves a value under a key in the session. A later request from the
same visitor reads it with `Core\Session::get()`.

A short-lived value is for a login. It is deleted when the visitor closes the browser. It is also
deleted when the visitor sends no request for `[session] short_lived`, which is 2 hours by default.
For a choice the visitor should keep, such as their language, use `Core\Session::setLongLived()`.

A new value replaces the old one, and the key becomes short-lived. The value can be a string, a
number, a bool, `null`, an array or an object.

The changed keys are saved when the request ends. If that save fails, the visitor gets your error
page with status `500`. With `backend = "shared"` in `[session]`, it fails for a session over about
8 MB or 32,764 keys.

The method throws a `LogicError` for a callable, in a program that handles no request, and after the
response headers are sent. It throws a `RuntimeError` when the session store (where the server keeps
session data) cannot be opened, and an `IOError` when it cannot be reached.

**The examples below** save a value, replace it, and delete it with a sign-out.
