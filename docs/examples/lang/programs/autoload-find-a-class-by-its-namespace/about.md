`autoload` tells Novis which folder your classes are in, so your program uses a class by its name
and never loads a file.

One `autoload` line connects the start of a namespace to a folder. With
`autoload('./src', { prefix: 'App', code: true });`, the class `App\Text\Greeter` is read from
`./src/Text/Greeter.nvs`. `App` is removed, the middle parts are folders, and the last part is the
file name. One prefix can have several folders, and they are searched in the order you wrote them.

The second argument lists what the line adds to the folder. `code: true` loads its classes by name.
`routes`, `commands` and `tests` add its `#[Route]`, `#[Command]` and `#[Test]` methods to your
program. With `discoverable`, `Core\Program::implementing<T>()` lists its classes. These four need
`code` too. Two lines for the same folder add up. A line with no feature does not compile, and
neither does a feature set to `false`.

`autoload('../../*/src', { prefix: 'Site', code: true });` uses every folder the pattern matches.
The folder `Shop/src` is the namespace `Site\Shop`. Without `prefix`, it is the namespace `Shop`.

In `autoload('../src', { prefix: 'Site\{..}', code: true });`, `{..}` is replaced by the name of
the folder that `..` points to. In `Blog/public`, the prefix is `Site\Blog`.

`links: true` reads a folder only for its routes. `Core\Router::url` can build a link to them.
Your program cannot call their classes. An example is
`autoload('../../*/src', { prefix: 'Site', links: true });`. A link to a route in a folder of your
own program needs `links: true` on that folder too.

**Good to know:** every `autoload` declaration is read when the program is compiled. A class that
cannot be found stops the compile with an error. `nvs check --autoload-map` shows which folders
each prefix uses.
