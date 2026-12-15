`autoload` tells Novis which folder your classes are in, so your program uses a class by its name
and never loads a file.

`autoload('./src', { prefix: 'App', code: true });` connects the namespace `App` to the folder
`./src`. The class `App\Text\Greeter` is read from `./src/Text/Greeter.nvs`. Novis takes the
prefix `App` off the front of the name. The middle parts are folders, and the last part is the file
name.

The second argument lists the features that the line adds to the folder. `code` loads its classes
by name. `routes`, `commands` and `tests` add its `#[Route]`, `#[Command]` and `#[Test]` methods to
your program. With `discoverable`, `Core\Program::classes<T>()` lists its classes. With
`links`, `Core\Router::url` can link to its routes. An `autoload` line in a package can only use
`code` and `links`. No prefix can start with `Core`.

A path such as `./*` matches many folders, and each folder name becomes the prefix of its classes.
A prefix cannot start with `Core`, so a folder named `Core` does not compile there.

Two lines for the same folder add up. A folder has the features of every line for it. So your
program can use the classes of another module and leave out its routes.
