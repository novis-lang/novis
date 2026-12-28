A JWT without an expiry, or past one, fails verification. There is no flag to disable the check and no
way for a caller to set an unbounded lifetime: a caller wanting a non-expiring credential is not using
JWT for what JWT is.

**`Jwt::verify` reads a present `nbf` too.** Another program may have signed the token with the shared
key. An `nbf` more than 60 seconds ahead is refused, and so is one that is not a whole number of
seconds. A header member that `verifyIssued` refuses, such as `crit`, is refused here as well. It costs a
program that wrote `nbf` as text through `Jwt::sign`, whose claims are text, its token.

**This is JWT's rule, not the roster's.** Its reasoning is about what a JWT is for, and the signed
cookie has carried no lifetime since it landed. Where a lifetime is genuinely a parameter — a detached
signature over a payload — it is *written and never omitted*, `null` included, which is a different
answer to a different question and is why the two are not one rule.

Expiry being unrepresentably absent is what makes a leaked token bounded rather than permanent, which
is the failure the historical implementations kept shipping (`rule:security/algorithm-comes-from-the-key`).
