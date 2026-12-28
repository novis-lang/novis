An example of how a coding agent (an AI assistant that writes code) finds the right method with the
`nvs agent` commands.

The agent has to print the length of a name. It knows the PHP function `strlen`, so it runs
`nvs agent find strlen`. The command finds nothing, because Novis has nothing with that name. The
agent then runs `nvs agent find length`. The result includes `Core\Str::length` and
`Core\Bytes::length`. `nvs agent show 'Core\Str::length'` prints the description, which says that
this method counts characters and not bytes. The agent uses it, and `nvs check` accepts the
program. For the name "Zoë" the program prints `3`.

`nvs check`, which finds errors in a program, helps too. A program that calls `strlen` does not
compile, and the error names `Core\Str::length` as the replacement.

The agent can also search for a statement of the language, such as `autoload`, which loads classes.
`nvs agent find autoload` returns the id of a section in the Novis documentation. `nvs agent show`
with that id prints the section.
