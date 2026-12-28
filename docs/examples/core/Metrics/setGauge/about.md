`Core\Metrics::setGauge` sets a gauge: a number that goes up and down, such as how many jobs are
waiting or how many connections are open.

Each call replaces the value. It does not add to it. When your monitoring system collects the
metrics, it gets the newest value. Calling `increment` or `observe` with the same name later throws a
`LogicError`.

A label is a name and a value that you add to a call, such as `database` and `orders`. Labels split
one gauge into several, for example one per database. Each of these separate numbers is called a
series. A label value from a request is not allowed, because every different value makes a new
series.

**Good to know:** a program cannot read the value back. All applications
of one server share the metric names. Start each name with the name of your application, such as
`shop_waiting_jobs`.

**The examples below** show a count of waiting jobs and the error for a name that is already a
counter. The last one has one gauge per connection pool.
