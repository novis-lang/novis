`queue()` returns the name of the queue that a job was added to. In a test,
`Core\Test::pushedJobs()` returns one `Core\Test\PushedJob` for each job, and `queue()` is one of
its methods.

The name is the `queue` option that your program gave to `Core\Queue::push`. If the call did not
give a `queue` option, `queue()` returns `default`.

Use `queue()` to check that a job goes to the right queue. For example, slow work can go to its own
queue. Then quick jobs in other queues do not wait for it.

**The examples below** show an invoice job in the `billing` queue, jobs without a queue name, and a
request that picks a fast or a slow queue from the plan of the customer.
