An LDAP filter is an immutable `Ldap\Filter` value, encoded straight to BER, whose values are data and whose attribute names are a sink. It is made by static functions — `equals`, `startsWith`, `endsWith`, `contains`, `present`, `atLeast`, `atMost`, `approximately` — and combined with `all`, `any` and `not`; there is no fluent chain, and no `<` or `>` because RFC 4511 has none. Base, scope, attributes and paging are search options, never part of the filter.

**The split follows `rule:security/sink-predicate`.** A filter on the wire is a BER structure, not
text, so a value is a framed octet string the server compares against and never parses: it accepts
`tainted`, and `*)(objectClass=*` or a NUL byte matches only itself. An attribute name selects what the
server evaluates, so it is a sink, checked against RFC 4512's attribute-description grammar, and
anything else throws `LogicError`. A value may be a string, bytes, an `int`, a `bool`, a `Core\Uuid`, an
`Ldap\Sid` or an `Instant`, encoded at search time by the table `rule:core-classes/ldap-value-types`
reads with, so a GUID filter matches the server's byte order.

**The names `Connection::add` writes are the same sink, and they arrive as an array's keys.** A
parameter cannot mark a key, so the call itself refuses a key that can come from outside the program:
a literal's key that is not a literal, a constant or a plain variable, a spread, and any other array
whose keys a visitor could have chosen (`rule:security/taint-propagation`). A method reference to `add`
does not compile (`E0793`), because a call through it has no written keys to check. The values stay data
and accept `tainted`. Without the refusal, a form posted as an array could add `objectClass` or
`userAccountControl` within whatever the bind account may write.

**No filter escaper exists.** The builder is the protocol's own shape, the way a bound parameter is
SQL's, so an escaper would be a second, weaker answer. `rule:core-classes/db-one-api` keeps query
builders out of `Core` because SQL has a text form the server executes; LDAP has none on the wire, and
that rule is about SQL. `Filter::parse` reads RFC 4515 text an operator wrote, and its parameter refuses
`tainted`. `toString` renders that text for a log and is itself `tainted`. `Ldap\Ad` adds AD's matching
rules as filters: `memberOf` with `nested: true` (`1.2.840.113556.1.4.1941`), `bitAnd` and `bitOr`
(`.803`, `.804`), `enabled` and `disabled`.

**A filter nests at most 100 levels of `all`, `any` and `not`.** Reading, writing and rendering a
filter walk it with a stack on the heap and never recurse per level: a task's stack is 1 MiB, and
the recursive walks of a filter 100 levels deep killed the process on aarch64's debug build. The limit
bounds what one filter costs each walk and the tree's drop, which still recurses in frames of a few
words, so a filter a request built in a loop cannot take every request on the core down with it. The
builder that would pass the limit throws
`LogicError`, and so does `parse` at the `(` that does; no filter a person writes comes near it.

A filter asks the memory limit before it copies an attribute name, a value or a group.

**Declined:**
- **`Filter::escape` beside text filters.** A second, weaker answer to a question the value builder
  settles, and an escaper over filter text is the catch-all `rule:security/launderers-are-sink-named`
  forbids.
- **A fluent filter chain.** `->and()` beside `all` would be two ways to write the same tree, and a
  chain's order is something a reader has to simulate.
- **Leaving filters and AD's types to a package.** A package cannot be a launderer
  (`rule:security/launderers-are-sink-named`), and a GUID read in the wrong byte order is a bug every
  caller would write once.
