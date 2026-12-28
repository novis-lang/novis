Limits how often something may happen for one key.

A key is what the limit is for: one account, one API key, one IP address. You say how many units the
key may use in a period, such as 5 per 15 minutes. Each call uses one unit, or the number you give as
`cost`. The result is a `Core\RateLimit\Decision`. It says whether the call was allowed, and how long
to wait when it was not.

The count is kept in the shared store of `[cache.shared]`, so all your servers count together. When
that store cannot be reached, `consume` throws an `IOError`. Your program decides what to do. For
a login limit, do not allow the login. For the monthly quota of a customer, you can allow the call.

Two applications that use the same store also count together when their keys are the same. Start each
key with the name of your application, such as `shop:login:42`.

**Good to know:** `Core\RateLimit::consumeLocally` counts in one server process only. It needs no store.

**The examples below** show the settings `consume` needs, a login limit, and an API quota.
