Builds a slow part of a page in a separate task, while the rest of the page is written.

`Core\Html::later` takes a callable and returns a placeholder at once. You write the placeholder
where the part belongs. When the page is finished, the output of the callable replaces the
placeholder. Several `later` calls run at the same time, so a page with three slow parts waits
for the slowest one, not for all three.

If the callable throws an error or calls `exit`, the page shows the `error` markup in its place. The
status stays the same. `deadline` sets the longest time the callable may run. On a route with
`slotted: true`, the browser gets the page first and each part as soon as it is ready.

**Good to know:** a callable in `later` cannot set a header, a cookie or the status. It can read
the request with `Core\Request`, but not its body. A body method throws a `LogicError` there, so
read the body in the main script and pass the value to the callable.

**The examples below** show two parts that run at the same time, a part that fails, and a part
that takes too long.
