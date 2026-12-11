`Core\Request::mount(): Core\Request\Mount` answers the three facts about the door a request came
through: `prefix(): string` is what the mount stripped from the path before the program saw it,
`captures(): array<tainted string>` are the mount's glob captures in order — `{1}` is `captures[0]` —
and `name(): ?string` is the block's `name` with its captures written in, or `null` for a block with
no `name` (`rule:http-server/a-mount-carries-no-policy`). The captures are `tainted` because they came
off the wire (`rule:security/tainted-qualifier`), so feeding one to a query launders normally; the
prefix and the name are the operator's own plain text. One member for the three, because a request
holding one mount's prefix and another's captures or name is a bug the shape rules out.
`Core\Test::request` states them with `mount`, `captures` and `mountName`, and `captures` or
`mountName` without a `mount` throws `LogicError`.

**`mount()` is never `null`**, where `route()` is. A request the table does not claim is an ordinary
served request, but every request that reached a program reached it *through* a mount, and a door that
strips nothing answers `""`, an empty array and a `null` name rather than an absence. With no request at all it
refuses, like every other reader of the class (`rule:security/request-state-throws-in-an-isolate`).

This is how one compiled table serves many tenants, and why `#[Route]` gains no `host` field: a path is
source state and a hostname is deployment state, so each lives where it changes, and the table stays
relocatable to `/ModuleA`, `/ModuleB` or `/` with no recompile. A program never derives its own prefix
from the request target.
