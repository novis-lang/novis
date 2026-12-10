Every `Core\Str` member that compares or searches text without case takes two boolean options.
`{ ignoreCase: true }` compares as if both strings had gone through `Core\Str::fold`, and
`{ ignoreCaseByLetter: true }` compares as if both had gone through `Core\Str::lower`. So
`Core\Str::equals("STRASSE", "straße", { ignoreCase: true })` is `true`, and the same call with
`ignoreCaseByLetter` is `false`. The short name gives the correct answer, because Unicode defines
caseless matching as folding.

**The members that take them** are the fifteen that look for text: `equals`, `compare`, `indexOf`,
`lastIndexOf`, `contains`, `startsWith`, `endsWith`, `countOf`, `before`, `after`, `afterPrefix`,
`beforeSuffix`, `split`, `replace` and `replaceAll`. One rule covers the class: a member that looks for
text takes both options, and a new one takes them too. Each one's reference card
(`rule:core-api/reference-card`) says which mapping each option uses, with `ß` and `SS` as its example.
Both default to `false`, and with neither the member compares bytes and compiles to what it compiled to
before the options existed, so an unused option costs nothing.

- **`ignoreCase`** maps each character by Unicode's full case folding, so `ß` is `ss` and `ﬁ` is `fi`.
  It is the comparison a program almost always means: a typed label against a list, an address
  against a stored one.
- **`ignoreCaseByLetter`** maps each character by Unicode's full lowercase mapping, word-final `Σ`
  included, exactly as `Core\Str::lower` does. `ß` and `SS` differ. It is for matching another system's
  rule, such as a database collation that lowercases, and it is the same-result fix of the info on
  `lower(a) == lower(b)` (`rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`).

**A search maps both sides and answers in the original.** Every member but `equals` and `compare`
searches the mapped haystack for the mapped needle, and every offset it returns or cuts at is an
offset in the original string. A match starts and ends on a whole original character and on a
grapheme boundary, so the needle `"s"` never matches half of `ß`. Each finds what `indexOf` finds
under the same option: `startsWith` is `indexOf` at `0`, `before` cuts where `indexOf` points, and
`afterPrefix("STRASSE-1", "straße", { ignoreCase: true })` is `"-1"`, cut where the match ends in the
subject. `split` matches the separator under the option, and its parts keep their own case. `compare`
orders the two mapped sequences character by character, and `natural` still applies to the digits
within them.

**A search of a mapped string warns where it can never match.** `contains(lower($x), "Admin")` is
always `false`, and so are `startsWith` and `endsWith` written the same way: `W1040`, whose help names
the option (`rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`). A search of
two mapped strings, `contains(lower($a), lower($b))`, has no info and is not compiled as the option,
because the two test grapheme boundaries in different strings and can give different results.

**Both options `true` is an error.** Where both are literals, the call does not compile, with `E1025`.
Where either is computed, the member throws the error it throws for any option it
cannot use, before it reads the text.

**`Core\Str::equals(a, b, { … })` is the clear comparison.** It returns a `bool`. With no case option it
is `a == b`, and the compiler compiles it so and raises an info whose fix is `a == b`. Both text
parameters are `Qual::Neutral`, as `compare`'s are: a tainted argument is allowed and a `secret` one is
not, because `==` on two secrets is the constant-time comparison
(`rule:security/secret-comparison-is-constant-time`) and `equals` stops at the first difference.

**`Core\Regex` keeps its `caseInsensitive` option.** It is PCRE's `i` flag, which compares letter by
letter and cannot fold, and its card already says that `ß` and `SS` differ there. Only `Core\Str`
changes, so a pattern keeps the flag every regex reader knows.

**What it trades.** Neither option copies a string. `equals` and `compare` stream both mapped sides and
stop at the first difference, and an all-ASCII pair compares by ASCII case alone. A search holds one
failure table over the mapped needle, as the case-sensitive search does, so its memory per call is
O(needle) and nothing outlives the call. The changed answers of the five older members are the cost:
`STRASSE` now finds `straße` where it did not, which Novis allows before its first release. The surface
gains one member and one option name, and loses `caseInsensitive`.

**Declined:**

- **A `lower` or `upper` string qualifier**, a type that says the text is already in one case. It is a
  fact about the content, so every `Core\Str` member would need a third classification beside
  `tainted` and `secret` to say what its result keeps. Lowercasing is not caseless matching either, so
  the qualifier would make the wrong comparison the typed one. And `==` would need its own rule to catch
  a `lower` value compared with one that is not.
- **One enum option**, `{ case: Core\Str\Case::Fold }`. It names the same two choices, and it is too
  long to write at every call.
- **`caseInsensitive` kept as a third name.** It would mean one of the two mappings, and a reader could
  not tell which from the name. One name per meaning is simpler, and the corpus moves once.
- **`ignoreCase` on `equals` alone, with lowercasing on the other members.** The same option name
  would give two answers for the same pair of strings in two members.
- **A case option on `Core\Arr`'s searches** (`contains`, `unique`, `difference` and `intersection`). An
  array search compares values, not text, and an option that applies to the string elements alone
  would be a second kind of equality beside the strict one every `Core\Arr` member uses. A program
  maps the elements first, or compares with `Core\Str::equals` in a callback.
