Limits how often something may happen for one key. All your servers count together.

A key is what the limit is for: one account, one API key, one IP address. You say how many units the
key may use in a period, such as 5 per 15 minutes. Each call uses one unit, or the number you give as
`cost`. The result is a `Core\RateLimit\Decision`. It says whether the call was allowed, and how long
to wait when it was not.

The count is kept in the shared store that the person who runs the server sets up. So every server
process and every machine counts together. When that store cannot be reached, `consume` throws an
error. Your program then decides what to do. For a login limit, refuse the login. For the monthly
quota of a customer, you can allow the call.

Two applications that use the same store also count together when their keys are the same. Start each
key with the name of your application, such as `shop:login:42`, to keep them apart.

**Good to know:** `Core\RateLimit::consumeLocally` takes the same arguments and counts in one server process only.
It needs no store, and its limit is less exact.

**The examples below** show the settings `consume` needs. Then they show a login limit that stops the
login when the store cannot be reached, and an API quota that writes response headers.
