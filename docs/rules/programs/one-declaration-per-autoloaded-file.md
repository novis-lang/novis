A file loaded through an autoload root contains exactly one top-level declaration — class, interface,
enum, `type` alias, attribute declaration or `extend` block — whose qualified name is the one the map
found the file by: the prefix, the directories under the root, and the file's base name. A block's
name is the one after its `as`, so `extend Core\Time\Date as BusinessDays` under `App\Time` is
`BusinessDays.nvs` in `App\Time`'s directory (`rule:classes/an-extend-block-adds-members-to-a-type`). Anything else, a namespace that differs
included, is `E_AUTOLOAD_FILE_SHAPE`.

This is not tidiness. Without it, whether `App\Helper` exists in the program depends on whether
something else happened to reference `App\Thing` declared in the same file first, which makes the
program's contents depend on resolution order: a non-reproducible build and an unkeyable cache. A file
declaring a namespace other than its map path does the same thing another way: its name would exist
only when something probed or a discovery scan listed that path.

The name compared is the full one the probe or the scan derived, against the declaration's name under
the namespace in force where it stands. A short-name difference names the file; a namespace
difference names what the file declares and the name the map finds it as.

Files reached by `require` are unaffected and may declare anything. The cost is that a helper enum or
`type` alias used by one class needs its own file, which PSR-4 already imposes as a convention and
Novis makes a diagnostic.

**Declined:**
- **The scan skipping a file whose namespace is wrong.** The mistake would stay invisible.
