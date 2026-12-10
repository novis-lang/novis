`arguments()` returns the `arguments` option that a job was added with. In a test,
`Core\Test::pushedJobs()` returns one `Core\Test\PushedJob` for each job, and `arguments()` is one
of its methods.

`Core\Queue::push` stores the arguments as JSON, and `arguments()` reads that JSON back. So the
test gets the same value that the job script gets. The value can change type on the way:

- An object becomes an array with one key for each property. Its class needs
  `#[Core\Json\Derive]`. Without it, `push` throws an error.
- An enum value becomes its number.
- Numbers, strings, `true`, `false`, `null` and arrays stay the same.

If the push had no `arguments` option, `arguments()` returns `null`.

The return type is `mixed`. Compare it with `Core\Test::assertEqualsDeep`, which checks every key
and every value inside the arrays.

**The examples below** show an address object that comes back as an array, an invoice with a list
of lines and an enum value, and a cleanup job with no arguments.
