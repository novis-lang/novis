Says why `Core\Mail::send` failed, and whether the same send can work later.

`Core\Mail\SendError::Kind` is declared in the class `Core\Mail\SendError`. The property `kind` of
`Core\Mail\SendError` has this type. It has three cases:

- `TryLater`: the server was busy or could not be reached. Nothing was sent, and the same send can
  work later. The error's `retryAfter` is the time to wait.
- `Rejected`: the server refused the message. Nothing was sent, and the same send fails again until
  somebody changes a setting, an address or the message.
- `Unknown`: the connection ended after the whole message was sent and before the server replied.
  The mail may have arrived.

**Good to know:** a queued job tries again only after `TryLater`. After `Unknown` it does not try
again, so a person does not get the same mail twice.
