Builds a slow part of a page in a separate task, while the rest of the page is written.

`Core\Html::later` takes a callable and returns a placeholder at once. Write the placeholder where
the part belongs. When the page is finished, the output of the callable replaces the
placeholder. Several `later` calls run at the same time, so the page waits only for the slowest one.

The `error` option is the HTML to show if the callable throws an error or calls `exit`. It is also
shown when the callable runs longer than the `deadline` option allows. The status stays the same. On
a route with `#[Core\Route(…, slotted: true)]`, the browser gets the page first. Each part then
follows as soon as it is ready.

**Good to know:** a callable in `later` cannot set a header, a cookie or the status. It can read
the request with `Core\Request`, but not its body. Reading the body there throws a `LogicError`. Read
it in the main script and pass the value to the callable.

**The examples below** show two parts at the same time, a part that fails, and a slow one.
