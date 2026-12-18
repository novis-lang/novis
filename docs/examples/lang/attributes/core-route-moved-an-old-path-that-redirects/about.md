`#[Core\Route\Moved]` keeps an old URL of a route working after you change its path.

Write it above the `#[Core\Route]` of a method, with the old path in `from`. A request to the old
path gets the status `308` and a `Location` header with the route's current URL. The server sends
this answer itself, so your program does not run for it. A `308` keeps the HTTP method and the body.
So the browser sends a `POST` form again to the new URL, with the same data.

A method can have several `#[Core\Route\Moved]` lines, one for each old path. `Core\Router::url`
always returns the current path.

**Good to know:** an `autoload` line can set `routePath`, a pattern for the route paths of a folder.
When you rename a route method or its class, the editor and `nvs code rename` change a path that
follows this pattern. They also add this line for you.

**The examples below** show a page that moved, a form that moved, and a route with two old paths.
