The error `Core\Mail::send` throws when the mail server or the network fails.

`SendError` extends `IOError`, so `catch (IOError $error)` also catches it. Its `kind` property says
whether the same send can work later:

- `TryLater`: the server was busy or could not be reached, and nothing was sent. `retryAfter` is the
  time to wait, such as 5 minutes.
- `Rejected`: the server refused the message. It refuses it again until something changes.
- `Unknown`: the connection ended after the whole message was sent, before the server confirmed it.
  The mail may have arrived.

`code` is the server's reply code, such as `451`, or `0` when there was no reply. `status` is the
detailed status, such as `4.7.1`, or `null`. `rejected` lists the addresses the server refused.

Part of the message is text that the mail server wrote. In that text, each control character (an
invisible character, such as a line break) is replaced with `�`. So you can print the message as it is.

**Good to know:** a job in `Core\Queue` reads `kind` and `retryAfter` for you. After `TryLater`, it tries
again after the wait. After `Rejected` or `Unknown`, it stops.
