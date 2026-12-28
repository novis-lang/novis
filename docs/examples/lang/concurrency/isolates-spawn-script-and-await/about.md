`spawn script "file.nvs"` runs another file while your program keeps going. It gives you a handle.
`await $handle` waits for that file and returns its result.

The result has four fields. `ok` is true when the file finished without an error. `value` is what the
file returned, and you convert it with `as`. `output` is what the file printed, when you wrote
`output: "capture"`. `error` has the class name and the message when the file stopped with an error.

To give the file a value, write `with(arguments: ...)` after the path. The file reads the value with
`Core\Script::arguments()`.

The value may contain a class reference, such as `Dog::class` in a `class<Animal>`. The file then gets
a reference to the class that has this name in the file. If the file has no class with that name, `spawn script` throws `LogicError`. The file's
result may contain a class reference too. Your program then gets its own class with that name. If your
program has no such class, `ok` is false.

A path in quotes is relative to the folder of the file that contains it. A path you build at run
time must be a full path, or `spawn script` throws `RuntimeError`. Build one with `Core\Path::join`.
`spawn script` can also start a static method, written `Class::method`. The method cannot return a
`secret` value.

A static method needs no permission, and neither does a file inside your application folder. For any
other file, `nvs.toml` must allow the capability `script.spawn`. A second `await` of the same handle throws `LogicError`.
