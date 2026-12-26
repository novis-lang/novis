`$provided == $expected`, where both operands are statically `secret`, lowers to a **constant-time**
comparison helper rather than the short-circuiting one every other operand pair uses. Nothing new is
spelled: `==` is the only equality operator (`rule:expressions/one-equality-operator`), the qualifier
is already known at the comparison, and the lowering picks the helper. Where exactly one operand is
`secret`, the qualifier has already poisoned the other
(`rule:security/secret-propagation`), so the pair is `secret` and the rule applies. That includes the
other side arriving as a `mixed` — a decoded request field, a header, a cache read — where the helper
reads the tag: a `string` or `bytes` payload of the side's own tag is compared in constant time, and
every other tag answers `false`, which is what the short-circuiting row answers for the same pair. An
operand is `secret` when any member of its type is — a `?secret string` or a `secret string|int` —
since it holds the credential whenever it is not the other member; compared against a `string` or
`bytes`, it takes the same helper. A pair where neither side is a plain `string` or `bytes` — a
`?secret string` against a `mixed` or a `?string` — still takes the short-circuiting row, because the
helper answers `false` for two `null`s.

A `match` arm and a `switch` label are that same comparison
(`rule:expressions/switch-match-equality`), so one with a `secret` subject or a `secret` label takes the
helper too. The checker marks all three forms, and one lowering reads the mark.

The gap it closes is narrow and real. Constant-time comparison is guaranteed inside the protocol
roster, and a dedicated equality member is available to anyone who knows to reach for it — but a
program comparing its own session token, API key or signature with `==` sits outside both, is a timing
oracle, and receives no diagnostic anywhere.

The cost, stated: roughly eight extra nanoseconds per comparison of two 32-byte values, invisible at
any scale a request reaches, and the comparison cannot early-exit, which is the entire point. Making
the operator right by construction is the only version that does not depend on every future call site
remembering.

**Declined:**
- **Refusing `==` on a `secret` and naming `Core\Hash::equals` in the diagnostic.** It is more explicit
  at the call site, but `==` is the one equality operator for every type
  (`rule:expressions/one-equality-operator`), and comparing a credential is something programs
  legitimately do.
