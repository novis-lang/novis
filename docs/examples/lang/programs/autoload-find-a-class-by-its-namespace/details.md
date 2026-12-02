One prefix can have several folders: `autoload(['./fixes', './vendor'], { prefix: 'Acme', code: true });`.
The folders are searched in the order you wrote them, and the first file found is used.

A path with a `*` uses every folder the pattern matches. With
`autoload('../../*/src', { prefix: 'Site', code: true });`, the folder `Shop/src` is the namespace
`Site\Shop`. Without `prefix`, it is the namespace `Shop`. A folder whose name is not a valid
namespace name, such as `.git`, is skipped. A path without a `*` needs a `prefix` (`E0343`). A
pattern with more than one `*`, or with a `*` that is only part of a folder name, does not compile
(`E0318`).

Every part of a prefix starts with a capital letter. A prefix such as `'app'` or `'App\*'` does not
compile (`E0327`). One part may be `{.}`, `{..}` or `{../..}`. That part is replaced by the name of
the folder the path points to from the declaring file. In `Blog/public/index.nvs`, the prefix
`'Site\{..}'` is `Site\Blog`.

`routes`, `commands`, `tests` and `discoverable` need `code` on the same folder. `code` may come from
another line. Without it, the program does not compile (`E0342`). `links` does not need `code`. A
folder with only `links` is read for its routes, and your program cannot call its classes. A link to
a route of your own program needs `links: true` on that folder too (`E0344`).

A class gets its routes, commands, tests and its place in `implementing<T>()` from its own folder.
Naming the class in your code does not add them. A file loaded with `require`, and the file you run,
have every feature.

Every value in the line is written directly in the code. A path in a variable does not compile
(`E0123`). These lines do not compile either:

- a line with no feature (`E0339`)
- a feature set to `false` (`E0340`). Delete the key instead.
- a key that is not a feature or `prefix`, or a key written twice (`E0341`)
- two lines that give one prefix different folders (`E0315`)

An `autoload` line is written at the top level of a file. Inside an `if` or a method it does not
compile (`E0233`). It covers the whole file, so it may come after the code that uses its classes. A
file that `autoload` loaded cannot contain an `autoload` line (`E0316`).

A file found through `autoload` declares one class, interface, enum or type alias. Its full name,
namespace included, must be the name the file was found by. Otherwise the program does not compile
(`E0317`). Folder and file names are case-sensitive, so `App\text\Greeter` does not find
`Text/Greeter.nvs`.

A class that no folder has is `E0303`, the same error as any name that is not declared. The error
lists the files that were searched. A folder that does not exist is allowed.
`nvs check --autoload-map` prints every prefix with its folders and the features of each, and lists
a folder that does not exist under `missing`.

Every `autoload` line is read when the program is compiled, from every file the program reads. The
order of the lines does not matter.
