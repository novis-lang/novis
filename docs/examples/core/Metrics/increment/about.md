`Core\Metrics::increment` adds to a counter: a number that only goes up, such as how many orders
were placed or how many logins failed.

Each call adds one. The option `by` adds a different amount, and it can never be negative. When your
monitoring system collects the metrics, it sees the total. A counter's name usually ends in `_total`.
Calling `observe` or `setGauge` with the same name later throws a `LogicError`.

A label is a name and a value that you add to a call, such as `status` and `paid`. Labels split one
counter into several, for example one per payment status. Each of these separate numbers is called a
series. A label value from a request is not allowed, because every different value makes a new
series.

**Good to know:** a program cannot read the total back. All applications
of one server share the metric names. Start each name with the name of your application, such as
`shop_orders_total`.

**The examples below** show counting one event, then adding more than one with `by`, then counting
payments by their result.
