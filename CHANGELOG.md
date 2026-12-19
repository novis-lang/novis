# Changelog

Every released version of Novis, newest first. Generated from the commit log by
`bun nv release` and prepended by the release workflow -- edit a section only to correct it,
never to add one by hand.

What a version number promises is
[`rule:packaging/the-versioned-surface-is-enumerated`](docs/rules/packaging.md#packaging-the-versioned-surface-is-enumerated):
it covers the language, the `Core` library, `nvs.toml`, the CLI, diagnostic identity, the
extension ABI and `serialize()` output -- and explicitly not the Rust APIs of the `nvs-*` crates.
Before 1.0 the breaking slot moves left: `0.MINOR` carries breaking changes.

A release is cut by [the release workflow](.github/workflows/release.yml), fired by hand from the
Actions tab; [docs/release.md](docs/release.md) is the procedure and what it needs configured.

## [0.0.9] - 2026-12-19

### Security fixes

- When two programs use the same source file, Novis now checks that file again if their subclasses or their `[[restrict]]` rules are different. Before, the second program could reuse the saved compile result of the first one. It could then run the wrong method, not protect a `secret` value, or run a method that `[[restrict]]` does not allow. CVSS 4.0: **9.1 Critical** ([`CVSS:4.0/AV:N/AC:L/AT:P/PR:N/UI:N/VC:H/VI:H/VA:N/SC:N/SI:N/SA:N`](https://www.first.org/cvss/calculator/4.0#CVSS:4.0/AV:N/AC:L/AT:P/PR:N/UI:N/VC:H/VI:H/VA:N/SC:N/SI:N/SA:N))
- Connections that wait between requests can no longer fill the server's memory. Past the memory limit, the server first closes those that sent only a part of a request, and then those that use the most memory. A running request is not closed this way, so a valid request still gets its answer. CVSS 4.0: **8.2 High** ([`CVSS:4.0/AV:N/AC:L/AT:P/PR:N/UI:N/VC:N/VI:N/VA:H/SC:N/SI:N/SA:N`](https://www.first.org/cvss/calculator/4.0#CVSS:4.0/AV:N/AC:L/AT:P/PR:N/UI:N/VC:N/VI:N/VA:H/SC:N/SI:N/SA:N))
- `body_idle_timeout` and `write_idle_timeout` now also close a connection while the server stops or reloads. A client that stops reading a streamed response is closed after `write_idle_timeout`. The program's next send then throws an error. CVSS 4.0: **6.3 Medium** ([`CVSS:4.0/AV:N/AC:L/AT:P/PR:N/UI:N/VC:N/VI:N/VA:L/SC:N/SI:N/SA:N`](https://www.first.org/cvss/calculator/4.0#CVSS:4.0/AV:N/AC:L/AT:P/PR:N/UI:N/VC:N/VI:N/VA:L/SC:N/SI:N/SA:N))

### Breaking changes

- `Core\Zip` throws a `ParseError` for an archive with a name such as `a//b.txt` or `./a.txt`, or one with a control character. Before, `entries` returned such a name. If the archive had both `./a.txt` and `a.txt`, `extract` wrote some files and then threw an `IOError`. Create the archive again with plain names, such as `a/b.txt`. `Core\Zip::createForFile` writes only names that `Core\Zip` can read.
- A `secret` value, such as a password, does not compile in a `Core\Test` assertion that shows the value in its message. This is the error `E0724`. Before, a failed assertion printed the secret in the test report. To compare two secrets, write `Core\Test::assertTrue($a == $b)`.
- `Core\Arr::sort` and the other methods that call `compareTo` throw a `LogicError` when the two objects have different classes. A class and its subclass are different classes. Before, `compareTo` ran and could read a property of the wrong class. To sort objects of different classes, give `Core\Arr::sort` a `comparator`. For a `Core\Heap`, give the `comparator` to `new Core\Heap`.
- A property of a class that implements `PropertyGuard` or `PropertyObserver` cannot be passed to an `inout` parameter: this is the error `E0439`. Novis calls the methods of these interfaces, such as `beforePropertySet`, when a property is written. Before, an `inout` call changed the property and did not call them. Read the property into a variable and pass the variable with `inout`. Then assign the variable to the property.
- `Core\Program::implementing<T>()` is removed. `Core\Program::classes<T>()` lists the same classes. `T` is the interface or class that they implement or extend. Write `foreach (Core\Program::classes<T>() as var $class)` and call `$class->create()` to get each object.
- `Core\Program::implementingWith<I, T>($member)` is removed. `Core\Program::classes` with the `withAttribute` filter finds the classes that have an attribute. Write `Core\Program::classes<I>({ withAttribute: T::class })`. `I` is the interface, and `T` is the attribute. In each listed class, `matches` lists every place the attribute is written, with its values.
- `Core\Program::constructors<T, C>()` is removed. `Core\Program::classes<T, C>()` lists the classes that implement or extend `T`. `C` is a callable type with the constructor's parameters, and `create` takes the same parameters. Write `Core\Program::classes<T, C>()`, and call `$class->create(...)` with the arguments of `C`. `$class->name` is the full class name.
- A WebSocket message larger than `[server.connection] max_message`, or a frame larger than `max_frame`, now closes the connection with the close code `1009`. `receive()` then returns `null`. Before, `receive()` threw an error and the client got no close code. Stop the loop when `receive()` returns `null`, as for a client that closes. A `catch` for the size error is no longer reached.

### New

- **Debug** in the status bar opens the debug viewer, also when no Novis file is open. When several `nvs debug` run, a list shows each one. For a viewer in a container, click **Paste the viewer's link** and paste the link that `nvs debug` printed.
- A class that implements `PropertyChangeObserver` has a method `onPropertyChanged`. Novis calls it after a write to a property, only when the new value is different from the old one. When you write one element of an array property, Novis compares only that element.
- `Core\Zip::createForFile` starts a zip archive at a path and returns a `Core\Zip\Writer`. The optional level is `0` to `9`, and the default is `6`. The archive is written to a temporary file, and `finish` renames it to your path.
- `Core\Zip::createForDownload` sends a zip archive to the browser as a download and returns a `Core\Zip\Writer`. It takes the same optional level as `createForFile`. Each file is sent as soon as it is compressed, so the whole archive is never in memory.
- `Core\Zip\Writer::add` writes one file into the archive from bytes, an open file, an upload or a generator. A name that is not safe to extract, such as `../a.txt`, throws a `RuntimeError`. `Core\Zip\Writer::finish` writes the end of the archive and returns its size in bytes.
- `Core\Compress::compress` and `Core\Compress::compressor` take a compression level as their last argument. The level is `0` to `9` for `Gzip`, `Zlib` and `Deflate`, `0` to `11` for `Brotli` and `1` for `Zstd`. A level outside the range throws a `RuntimeError`.
- A download stream that the program does not end writes a line to the error log. The message now names `finish()` as well as `end()`, because a writer's download ends with `finish()`.
- `Core\Zip::stream` returns one file of a zip archive in chunks of 64 KiB. Only one chunk is in memory at a time, so the file may be larger than the memory limit. Use it in a `foreach` loop, or pass it to `Core\IO::writeStream`.
- `Core\Zip::extract` writes each file a block at a time, so a file may be larger than the memory limit. The total output is limited by `[limits] max_decompressed_streamed`. When a file fails, for example because it passes a limit or its checksum is wrong, nothing stays under its name.
- `[limits] max_decompressed_streamed` sets the largest output of one `Core\Zip::stream` or `Core\Zip::extract` call. The default is 1 GiB. It also limits each sheet the spreadsheet reader reads in chunks.
- `#[Core\Route\Moved(from: '/old/path')]` keeps an old URL of a route working. A request to the old path gets a `308` to the route's current URL, with the same path values and query string. Your program does not run for it.
- `nvs code fill-paths` writes a `path` into every `#[Core\Route]` that has none, from the `routePath` of its folder or from `/{class}/{method}/{params}`. The editor has the same change for one file, as the source action "Fill every missing route path in this file". A route that has a path does not change.
- An `autoload` line can set `routePath`, such as `routePath: '/admin/{class}/{method}'`. The editor and `nvs code fill-paths` use it to write the path of a route in that folder. It does not change what your program serves.
- Renaming or moving a route method or its class also changes a route path that follows the folder's `routePath` pattern. The same edit adds `#[Core\Route\Moved]` with the old path, so the old URL redirects to the new one. A path that you wrote yourself does not change.
- `nvs debug list` prints each `nvs debug` that runs for your user account, with the link to its viewer and its project folder. It tests each link before it prints it. `--json` prints the same list as JSON.
- `nvs debug open` opens the debug viewer in your browser and signs the browser in. You do not need to copy a link. `--new-token` creates a new token and signs every browser out.
- `[debug] url` sets the address that your browser uses for the debug viewer. Set it when `nvs debug` runs in a container that publishes its port as another port, or behind a proxy. `nvs debug` and `nvs debug link` print their link with this address.
- Novis now creates one debug viewer token for your user account, and every `nvs debug` uses it. Run `nvs debug open` once in each browser. The browser then opens every `nvs debug` on your computer for 400 days.
- The editor now shows error `E0658`, as `nvs check` does. A call has this error when it needs something, such as `fs.read`, that the `[grants]` table in `package.toml` does not give to its namespace.
- The `compile:` line of `nvs check --count`, `nvs run --count` and `nvs test --count` now counts `parsed` files, `stat` calls, `store_reads` and `store_writes`. The server's `program loaded` and `program reloaded` log lines have the same counts, and `program loaded` has a `why` field. It says why the server compiled the program again and did not use its compile cache.
- `nvs code reach` and the editor's "used by" count now follow calls through an interface, a callable and `Core\Reflect`. So every test that runs a method is in the list. The last line says `at least` only when a `Core\Reflect` call gets both its class and method names from variables.
- `nvs code rename`, `nvs code move` and the other commands that change files now check their changes faster in a project with many scripts. The warning about files with errors now shows the message of each file's first error. The JSON lists it as `message` under `filesWithErrors`.
- `Core\Program::classes<T>()` returns every class of your program that implements or extends `T`. Filters such as `hasMethod`, `withAttribute` and `inNamespace` keep only the classes you need. `$class->create()` creates a new object of a listed class, and Novis checks every constructor while it compiles.
- `Core\Reflect\PropertyInfo::hasGetHook()` and `hasSetHook()` tell you whether a property has a `get` or a `set` hook. A hook is code that runs when the property is read or written. The result is also `true` when a parent class declares the hook.
- `Core\Reflect\MethodInfo::declaringClass()` returns the full name of the class that declares a method. For a method that a class inherits, the result is the name of the parent class.
- `Core\Test::assertFalse` checks that a `bool` is `false`.
- `Core\Test::assertNotNull` checks that a value is not `null`. Every other value passes, also `0` and an empty string.
- `Core\Test::assertNotSame` checks that two values are not identical. It fails when `assertSame` would pass, and the message shows the value.
- `Core\Test::assertNotEquals` checks that two values are not equal. It fails when `assertEquals` would pass, and the message shows the value.
- `Core\Test::assertGreaterThan` checks that a value is greater than a limit, as `>` does. The message of a failed check shows both values.
- `Core\Test::assertGreaterThanOrEqual` checks that a value is greater than a limit or equal to it, as `>=` does. The message of a failed check shows both values.
- `Core\Test::assertLessThan` checks that a value is less than a limit, as `<` does. The message of a failed check shows both values.
- `Core\Test::assertLessThanOrEqual` checks that a value is less than a limit or equal to it, as `<=` does. The message of a failed check shows both values.
- `Core\Test::assertContainsText` checks that a string contains another string. `A` and `a` are different characters, as in `Core\Str::contains`.
- `Core\Test::assertNotContainsText` checks that a string does not contain another string. The message of a failed check shows the position where it was found.
- `Core\Test::assertHasText` checks that a string has at least one character that is not whitespace. `null` and a string of only whitespace fail.
- `Core\Test::assertNoText` checks that a string is `null`, is empty or has only whitespace.
- `Core\Xml\Node::find` returns the first element inside a node that matches a CSS selector, or `null`. You can use a tag name, `*`, `#id`, `.class`, `[name]` and `[name=value]`. `nav a` finds a link at any depth inside `nav`, and `nav > a` finds only a direct child.
- `Core\Xml\Node::findAll` returns every element inside a node that matches a CSS selector, in the order of the document. It takes the same selectors as `find`.
- `Core\Xml\Node::textContent` returns all the text inside a node, at every depth. For `<p>Hello <b>world</b></p>`, the result is `Hello world`.
- `Core\Test\Response::html` reads the body of a test response as an HTML page. Use `find` on the result to check one element of the page.

### Faster

- `unset($grid["a"]["b"])` removes the element without a copy of the inner array. Before, each call copied the whole inner array, so a loop that removed many elements was slow and used a lot of memory.
- In development, the server now uses a saved file sooner, most of all in a large program. A change to a comment compiles only the function that contains the comment. When the server already compiles the files you saved, `nvs reload` now waits for that compile and starts no second one.
- `nvs check`, `nvs run`, `nvs test`, `nvs serve` and the editor now use each other's check results from the compile cache. For example, `nvs run` and `nvs test` after `nvs check` check no file that did not change. When you save a file in the editor, a later `nvs check` does not check that file again.
- After you edit a file, `nvs test` and `nvs test --watch` now take the files you did not edit from the compile cache in the data folder. A `nvs test` run after `nvs test --watch` compiles no file again. The test results are the same.
- The warnings `W1032` and `W1033` tell you that a function copies a whole value when it changes it. After you edit a file, `nvs check` now reads these warnings from the compile cache for the files you did not edit. The warnings are the same.
- The warnings `W1032` and `W1033` tell you that a function copies a whole value when it changes it. After you edit a file, the editor now reuses these warnings for the files you did not edit. It keeps them in memory while the project is open.
- `Core\Arr::hasKey($a, $k)` is now as fast as `isset($a[$k])`. An `int` key on a list reads the entry directly. The result is the same as before.

### Fixes

- When a CSS selector has a character that is not allowed, the error of `Core\Xml\Node::find` shows the character as you wrote it. Before, one `\` was shown as two.
- The message of a failed `Core\Test::assertCalled` or `Core\Test::assertNeverCalled` shows `«redacted»` for an argument of a `secret` parameter. Before, the message showed the secret.
- `Core\Config::set` changes a setting while your program runs, and `Core\Config::restore` puts the configured value back. A change to `log.level`, `log.format` or `mode.default` now applies to the next line your program logs. Before, a change after the first logged line had no effect on the log.
- Passing a property of a `mixed`, an `object` or an anonymous object to an `inout` parameter is the error `E0439`. Before, the compiler crashed.
- Novis calls `beforePropertySet` and `beforePropertyUnset` of a `PropertyGuard` class when you write or remove one element of an array property. This now also works when the variable has a union type, such as `Page|Post`. Before, the methods were not called there.
- The editor no longer reports a link to a route in another file as a link to a method with no route. It also checks the keys and values of that link's `$params`, as `nvs check` does.
- The debug viewer now shows in its VS Code panel. Before, the panel stayed empty in the desktop editor, because `nvs debug` did not allow the editor's window to show it.
- After a restart, `nvs serve` takes compiled code from the compile cache. Each `require` in that code now runs the file it names. Before, two required files could run each other's code.
- Code that runs in a `Core\Html::later` function or in a task now finds the routes of the program. Before, `Core\Router::url` and `Core\Router::urlSigned` threw an error there when the method came in a variable or a parameter. `Core\Router::match` returned `null` there.
- A call on a value of a union type, such as `Child|Twin`, now gives warning `W1003` when it passes a deprecated parameter. The same call on one class already gave it. With `[errors] deprecated` set to `log` or `throw`, the call now also logs or throws `Core\DeprecatedError` when it runs.
- The editor now checks a `.nvs` file again when a file that its `@see` or `@example` names changes on disk. For example, when you delete the heading that a `@see` names and save the Markdown file, error `E0323` appears at once. You do not need to edit the `.nvs` file first.
- A test file can use a helper class that another test file in its folder loads with `require`. The editor, `nvs code` and `nvs check <file>` no longer show an error for it. A test file that loads a helper with `require` can also use the classes of the other files in its folder.
- `Core\IO\File::close` now always releases the lock of the file before it returns. Before, on Linux and macOS, the lock could stay held for a short time while another request started a program with `Core\Process::spawn`. A `lock()` call at that time threw an error.

### Internal changes

406 further commits: docs (180), chore (150), test (52), refactor (16), wip (8).

### Details

#### Features

- **cache**: a lowered part is keyed on its file's grant lines, and a grant edit checks no file ([`4dad4dfc`](https://github.com/novis-lang/novis/commit/4dad4dfce999d144c51f79c1b3527350be7bb11c))
- **cache**: a record is kept per read set and a part per placement, so no command replaces another's ([`03a527e3`](https://github.com/novis-lang/novis/commit/03a527e3ffaac180600eae1be4d41c8b57f6bde7))
- **cache**: one key function keys a file's record for every command and the editor ([`91e7a6e6`](https://github.com/novis-lang/novis/commit/91e7a6e6b944fec4a540c5639155ddc87f90add7))
- **cache**: the backtracking policy is out of the store's environment and in the manifest's key ([`6da1fe0a`](https://github.com/novis-lang/novis/commit/6da1fe0a73846964e14079bc15c11a63d1eace8e))
- **cli**: a reload joins a compile of the disk it sees and stops only one of a disk that moved ([`d16b9317`](https://github.com/novis-lang/novis/commit/d16b93179342bc543dc7c8bcf92796ca496574a7))
- **cli**: a server's body edit splices its file into the kept walk and reads no grants ([`00c6c3ed`](https://github.com/novis-lang/novis/commit/00c6c3edf979f9a52f54c918a50df7e4815ba170))
- **cli**: a whole-program miss names its cause under --count ([`dd0b32f8`](https://github.com/novis-lang/novis/commit/dd0b32f8451ca0919ae1530a4b180e55ed20cb45))
- **cli**: nvs check takes its copy and form warnings from its own lowered parts ([`2dc728da`](https://github.com/novis-lang/novis/commit/2dc728da521a2e98802fa0754cb7a2a1cd7abe7e))
- **cli**: nvs code fill-paths writes every missing route path, with --dry-run and --json ([`9a0da2de`](https://github.com/novis-lang/novis/commit/9a0da2de45fa198d2a352cd78ae0af61a952ac87))
- **cli**: nvs test --watch opens the store and keeps its code and lowering between passes ([`26fc2810`](https://github.com/novis-lang/novis/commit/26fc2810c6817688190cf7235be66e16145c1312))
- **cli**: the compile line counts parses, stat calls, store work and files placed ([`d20eba35`](https://github.com/novis-lang/novis/commit/d20eba3545f8c6015c69bf4dbae2bfd50a509c1b))
- **cli**: the step times name a server compile's rest, the time it spent in no other step ([`ceaef10c`](https://github.com/novis-lang/novis/commit/ceaef10c91e4b75f9c560d8c8aab53ec040e70a2))
- **cli**: the step times name every reload step, and a server's round prints its own line ([`c9360d7c`](https://github.com/novis-lang/novis/commit/c9360d7c3cf01835dff682c54b6bd168c7b05ca1))
- **cli**: the step times name the kept pieces a placement builds ([`2673a0f8`](https://github.com/novis-lang/novis/commit/2673a0f84ac9359b106cce64c40ae4f0f35fe9a0))
- **code**: the error warning prints each file's first error message ([`fe103989`](https://github.com/novis-lang/novis/commit/fe103989066a8c071fb011b42d9bc49a0ebf4115))
- **compress**: Core\Compress::compress and ::compressor take a level in each codec's range ([`8f4bb856`](https://github.com/novis-lang/novis/commit/8f4bb8563b3241cb5ec55df6b132cf674fcf570c))
- **config**: a streamed decompression has a ceiling of its own, [limits] max_decompressed_streamed ([`60fb8f65`](https://github.com/novis-lang/novis/commit/60fb8f653954e4d1adcbf4c1e19ad1e6ecbde3e3))
- **count**: the work counter counts each source text hashed ([`8a494337`](https://github.com/novis-lang/novis/commit/8a49433787a452ad36d48b72119a86e6ed826eea))
- **count**: the work counter counts the front end's whole-program steps ([`e4399104`](https://github.com/novis-lang/novis/commit/e4399104e9468e774c62be4297786b22b99d1728))
- **debug**: [debug] url names the address a browser opens, and nvs debug list checks the one the project names ([`b280d3a8`](https://github.com/novis-lang/novis/commit/b280d3a88b7e743a2e7c9dc344b49b62542bd06c))
- **debug**: every running nvs debug is listed, and nvs debug list names each with a checked link ([`1af106ed`](https://github.com/novis-lang/novis/commit/1af106ed6f5edf7a2a045e7e7a5178cb207e91d7))
- **debug**: one token per person signs a browser in once, and nvs debug open opens the viewer ([`3fc07dd4`](https://github.com/novis-lang/novis/commit/3fc07dd45087ad19c43f74280f59542e9d5a6f63))
- **diagnostics**: the work line counts class descriptors built and compiles retried ([`2bad7fcd`](https://github.com/novis-lang/novis/commit/2bad7fcd20b9028cb693fac7d432051a303b5fb8))
- **hir**: a class query opts the program into the discovery scan ([`6fbbcdf1`](https://github.com/novis-lang/novis/commit/6fbbcdf1a61ba0d5caaeb9960cadb961afaf3744))
- **hir**: a file's walk shape says whether a kept resolution holds for its edit ([`3e28f549`](https://github.com/novis-lang/novis/commit/3e28f5490abd70f7ddb0bddf81e147c2c4687cf1))
- **hir**: a kept walk splices a moved file's spans where a fresh walk would build the same tables ([`62f840ab`](https://github.com/novis-lang/novis/commit/62f840ab820dc4c210df58906f9e498ddeae08ba))
- **hir**: nvs_hir::route_path parses, checks and expands a routePath template ([`e3bbcddf`](https://github.com/novis-lang/novis/commit/e3bbcddfcc088c4e94b00fc777ecb08b67c38bc5))
- **ir**: a lowered part carries its file's rereads and hand cuts ([`1155bbf5`](https://github.com/novis-lang/novis/commit/1155bbf5d0da2b1875d2d8a5d0c70294129b778e))
- **ir**: a whole write that changed a property calls onPropertyChanged ([`a6e8931c`](https://github.com/novis-lang/novis/commit/a6e8931c96326b3a829b4d3e9f891b8148be1dd9))
- **ir**: an element write that changed the element calls onPropertyChanged ([`fba34a0c`](https://github.com/novis-lang/novis/commit/fba34a0cb7eee332d1aa9c9cc2e3eb731497765b))
- **lsp**: a class query's bag completes its filters, and a row's property hovers its card ([`161d6c0f`](https://github.com/novis-lang/novis/commit/161d6c0f9f2b4ade332a33fd093add342868160e))
- **lsp**: a rename rewrites every route path its old names derived and redirects the old one ([`d9f046c1`](https://github.com/novis-lang/novis/commit/d9f046c13272bf64950409ba4d29b71c6ce4ae0c))
- **lsp**: a route in a file another program autoloads is offered its folder's routePath path ([`5b109717`](https://github.com/novis-lang/novis/commit/5b109717ddf33791fa426d134d15be5e54cc5ab7))
- **lsp**: a source action fills every missing route path of the open file from E0747's own fix ([`937d078a`](https://github.com/novis-lang/novis/commit/937d078a5ce4761a6942944562c8af048e1000d8))
- **lsp**: an autoload bag offers routePath, and its string offers each placeholder and transform ([`c73a2dad`](https://github.com/novis-lang/novis/commit/c73a2dad601a4915f713b359739a8021d7308978))
- **lsp**: reach follows a Core\Reflect call to each method it can name ([`2a5da5be`](https://github.com/novis-lang/novis/commit/2a5da5be16f156f2cdd6186d1e6c17ba42b7c9c3))
- **lsp**: reach follows a method taken as a callable value ([`50fed5d9`](https://github.com/novis-lang/novis/commit/50fed5d949168bf92101777d0441689b5abd4104))
- **lsp**: reach follows dispatch, mixed receivers and constructors ([`a8b3911a`](https://github.com/novis-lang/novis/commit/a8b3911a38e7c510de0d743292c9c4bf2c88e027))
- **lsp**: the editor runs the grant pass with the application's grants and shows E0658 ([`94b20fad`](https://github.com/novis-lang/novis/commit/94b20fad8b8e45e3148334a6e272ff939bd354b9))
- **lsp**: the editor writes a saved file's record as its settle ends ([`515a0b63`](https://github.com/novis-lang/novis/commit/515a0b635fe0415f8f2d395c30ca7755c8244a64))
- **lsp**: the editor's copy warnings link each file's kept lowered part ([`d06b1558`](https://github.com/novis-lang/novis/commit/d06b15583e10ecc1bbc46a4f313b5ba9034b39bf))
- **lsp**: the session keeps each entry's last clean walk with its grants and packages ([`9c9000a8`](https://github.com/novis-lang/novis/commit/9c9000a86095b48f49716d88ae4dbab5b6cf3964))
- **nv**: a security entry carries a CVSS 4.0 vector, and the notes list fixes by score ([`90c420c2`](https://github.com/novis-lang/novis/commit/90c420c26202d16c28bd5f0292ddb601912198f0))
- **nv**: serve-mem --steps prints each reload step's median from the server's step times ([`ba96e0fe`](https://github.com/novis-lang/novis/commit/ba96e0fea7183a9377435c16032f1b1b2a1ceefd))
- **nv**: serve-mem times a save to the first request that runs it ([`cd8e96e3`](https://github.com/novis-lang/novis/commit/cd8e96e3558a8b88e0e6d6550283b33fd568c51f))
- **nv**: work-matrix bounds a new process's store reads by each loaded file's stored files ([`d7ad82aa`](https://github.com/novis-lang/novis/commit/d7ad82aa0f62569b33c0594928151135e5fb03c3))
- **nv**: work-matrix counts every command's compile work by scenario and size ([`137529d8`](https://github.com/novis-lang/novis/commit/137529d86775b115e2303d214af99d47c3142ed7))
- **nv**: work-matrix judges its bounds, and the full matrix is recorded ([`5e8a532c`](https://github.com/novis-lang/novis/commit/5e8a532cb3507a655b619c79a749fba19362b29b))
- **programs**: a class query with withAttribute builds its rows and matches at each evaluation ([`9b56776f`](https://github.com/novis-lang/novis/commit/9b56776f39fc5350e31bbc8c950c0a3d08948e6c))
- **programs**: a class query without withAttribute is one constant array of immortal rows ([`7b1ceba6`](https://github.com/novis-lang/novis/commit/7b1ceba6481ea1d937814872f5b7f90e90723331))
- **programs**: create() on a class query row builds its class with C's arguments ([`687d4ebb`](https://github.com/novis-lang/novis/commit/687d4ebb627dbae9267941ae98f7835476384044))
- **reflect**: PropertyInfo says which hooks a property has, and MethodInfo names its declaring class ([`2b90f0f9`](https://github.com/novis-lang/novis/commit/2b90f0f9fa64afa4167153d8f281a91f481f2e2c))
- **runtime**: OwnedValue owns a value's reference, and a baseline pins each member's steps ([`2415b16c`](https://github.com/novis-lang/novis/commit/2415b16cb67b2196248134ad52c6a5102c3c9524))
- **runtime**: a rename that never replaces, beneath a handle, behind fs.write ([`aa21c562`](https://github.com/novis-lang/novis/commit/aa21c56246f9b5814cdab415c081f9726980347b))
- **serve**: the server's records count parses, stat calls, store work and files placed ([`0a35f08d`](https://github.com/novis-lang/novis/commit/0a35f08da9c4be143a26c0bb29be621375064189))
- **server**: a request to a moved path gets a 308 to the route's current URL at the door ([`8cb4c5ad`](https://github.com/novis-lang/novis/commit/8cb4c5ad252b69561fc53eb6e14c750f5c4848bc))
- **server**: connections between requests are shed once the server's memory is full ([`000044a6`](https://github.com/novis-lang/novis/commit/000044a6b1d0f2c6d0610fcb92f44b0db1ea01f0))
- **spreadsheet**: a streamed sheet stops at [limits] max_decompressed_streamed ([`ddcfbe92`](https://github.com/novis-lang/novis/commit/ddcfbe920ecdb7034223650365315db6162960c3))
- **stdlib**: Core\Program::classes and its FoundClass row are registered ([`bfe94746`](https://github.com/novis-lang/novis/commit/bfe94746bc67ec8e422677f66e63b646568fa8b9))
- **steps**: the fold names its surfaces and moved passes, and the check its copy ([`b9fdf9d6`](https://github.com/novis-lang/novis/commit/b9fdf9d676325e51bb7ac8ad7f32fc12e034b1c5))
- **steps**: the front end and the check name their parts ([`82d73d07`](https://github.com/novis-lang/novis/commit/82d73d07b245786293f6b42fa2e1497796acdea8))
- **syntax**: an autoload bag's routePath takes a quoted string, and a second one is a key written twice ([`3a40ce03`](https://github.com/novis-lang/novis/commit/3a40ce03be501ec4f3fd6e2849f9ea6a2525892c))
- **test**: Core\Test checks false, not null, difference and text with one call each ([`627d1b46`](https://github.com/novis-lang/novis/commit/627d1b46f0d4957f35068b12fcf267e0ef718dc6))
- **test**: Core\Test checks greater and less with one call each, and shows both values ([`3ee0113e`](https://github.com/novis-lang/novis/commit/3ee0113edb7422c9f13c80c83cef550a14172279))
- **test**: Core\Test::request answers a moved path with the door's 308 and its Location ([`94960372`](https://github.com/novis-lang/novis/commit/949603729e94c3d70dd039c9e4cf5175a5686273))
- **tools**: nv scaling --budget takes path filters and skips a bench whose service is down ([`53c81d1f`](https://github.com/novis-lang/novis/commit/53c81d1ffb57a14c50c1e7c230fba8d14da5ee89))
- **types**: #[Core\Route\Moved] compiles into moved rows that join the duplicate-route check ([`bc62a163`](https://github.com/novis-lang/novis/commit/bc62a16379aa6895db1fc1666a41cca96c346747))
- **types**: Core\Program::classes is checked, its five filters read as literals off the options bag ([`382c17f0`](https://github.com/novis-lang/novis/commit/382c17f0cde73e82abf9d6e4015938aa47f115fa))
- **types**: PropertyChangeObserver is declared, and a write records its onPropertyChanged call ([`d73df68b`](https://github.com/novis-lang/novis/commit/d73df68beb5ed32185bac0173686773e3cce8fa7))
- **types**: a file's anonymous functions are numbered within the file, so its record holds in any load order ([`1c8bf04c`](https://github.com/novis-lang/novis/commit/1c8bf04c0db1484c984456bcb38e907b22466f08))
- **types**: an assertion that would print a secret argument does not compile ([`dfe850df`](https://github.com/novis-lang/novis/commit/dfe850df574f44feac9fb304d7664ce1ad20f416))
- **types**: create() and matches on a class query's rows are checked ([`b7d14ba4`](https://github.com/novis-lang/novis/commit/b7d14ba4b8478dd07619293687da157b88629a97))
- **types**: the E0747 fix writes the path of its folder's routePath template ([`a971a41b`](https://github.com/novis-lang/novis/commit/a971a41bb23e6316e91639f8c4f3046de84377be))
- **types**: the host, queue-name and backtracking verdicts are a pass over the check records ([`59fb62aa`](https://github.com/novis-lang/novis/commit/59fb62aa69baf1e426fd5f1c04630b0564f3233c))
- **types**: the namespace grants are a pass over the checked result, and a file's record names no grant ([`d717e0eb`](https://github.com/novis-lang/novis/commit/d717e0eb2d65ec1d1391f2e3deb5498f5c54f30e))
- **vscode**: the debug viewer button and the status bar open a service nvs debug list names ([`e251ade8`](https://github.com/novis-lang/novis/commit/e251ade8c41864f2bebbbe445558ba59392e7fda))
- **xml**: a node finds elements by a CSS selector, and a test response parses as HTML ([`0d6ad503`](https://github.com/novis-lang/novis/commit/0d6ad503b0480f2a34eb42ce3b1ad400e29b74fe))
- **zip**: Core\Zip::createForDownload streams an archive to the browser ([`b9d541a0`](https://github.com/novis-lang/novis/commit/b9d541a004e57f2b5fed280f388f5ffe550510a3))
- **zip**: Core\Zip::createForFile returns a Core\Zip\Writer that streams an archive to a file ([`5a27bcc7`](https://github.com/novis-lang/novis/commit/5a27bcc7b3a365d3e424503b3f88d836d171216b))
- **zip**: Core\Zip::stream gives one entry as a walk of chunks, on the decoder extract runs ([`fef05d8c`](https://github.com/novis-lang/novis/commit/fef05d8ce451a00d50ea610ddc59812b6633fa39))
- **zip**: extract writes each entry a block at a time under max_decompressed_streamed, through a part file ([`020abd2a`](https://github.com/novis-lang/novis/commit/020abd2a7bfba5f1d7243ca2a153208fe466cb20))
- **zip**: nvs-zip-frame frames every zip the tree writes, the spreadsheet's included ([`9d91b928`](https://github.com/novis-lang/novis/commit/9d91b9285c7de55333a9d4b8323098af8a1dcbbf))

#### Fixes

- **benches**: the Html parse bench parses all three pieces, and the assertions bench ramps until it settles ([`cb978926`](https://github.com/novis-lang/novis/commit/cb97892624cc1855541280077544494d3bb4513a))
- **benches**: the assertLessThanOrEqual bench ramps until its counts settle ([`8fc0d9e5`](https://github.com/novis-lang/novis/commit/8fc0d9e52e05c5f0b8caef6456f58f8a260e8fc2))
- **cache**: a grant or restriction change reaches every warm start ([`7eb6a9a4`](https://github.com/novis-lang/novis/commit/7eb6a9a46cb3a93424672b2992d78c3483b5484b))
- **cache**: a start names each configuration file by the path its read resolved ([`a818c93a`](https://github.com/novis-lang/novis/commit/a818c93a245998768fd274ba40f417ba008df5e9))
- **check**: a file in a test folder sees the program nvs test compiles for it ([`93cc814d`](https://github.com/novis-lang/novis/commit/93cc814d2ab87e7532b8215fda84d669abfb7ea8))
- **ci**: the pre-push check runs the C-dependency ledger ([`adfa2949`](https://github.com/novis-lang/novis/commit/adfa2949339a245294e2c6ec6cb1c84bb621e32a))
- **cli**: a program that discovers its packages by a glob writes its manifest ([`18d39532`](https://github.com/novis-lang/novis/commit/18d39532fbc7e14fe15c53fe8663765f3e1f19d6))
- **cli**: a program using a built-in component's Novis source writes its manifest and parts ([`494bc329`](https://github.com/novis-lang/novis/commit/494bc329470e917ed4c04e039d6d70de1a11a4e9))
- **cli**: a program whose extension carries Novis source writes its manifest and parts ([`78f4939e`](https://github.com/novis-lang/novis/commit/78f4939ea6710c7c9e7a99bb60231b1341a22af8))
- **cli**: a start that reuses a doc tag's verdict reads the file the tag names again ([`b5eb25ab`](https://github.com/novis-lang/novis/commit/b5eb25ab19d3db3f189d36a1c5b14bdca2f18498))
- **cli**: a step time keeps only the time in no nested step ([`add927cc`](https://github.com/novis-lang/novis/commit/add927cc4d8cf7a4d076e7b7bf7896cc8f356ac6))
- **cli**: nvs test --watch writes its manifest, and nvs test after it starts from it ([`0f5e6fd6`](https://github.com/novis-lang/novis/commit/0f5e6fd6013eef4273d578ee598f26df6af661ab))
- **cli**: the compile check's thread frees its kept buffers when it rests ([`611f4b63`](https://github.com/novis-lang/novis/commit/611f4b63083d000d74a0201e0650491ec36b6561))
- **cli**: the compiler's doc links name rekey_to, and the tree is formatted ([`eb8a2ad4`](https://github.com/novis-lang/novis/commit/eb8a2ad4ab3eb8134b4ca82705aca9b8a7670746))
- **cli**: the reload checker's channel allocates nothing at its first message ([`a175e298`](https://github.com/novis-lang/novis/commit/a175e29882c46b117682748d4bb660ec6966a053))
- **cli**: warm_start counts a source file's records apart from its check parts, and the roadmap lists route-path-rules ([`33858eb5`](https://github.com/novis-lang/novis/commit/33858eb5bc41aa33e81461f14a8db63abb8c9c05))
- **config**: a log level or format set at run time applies to the next log write ([`c24e6d83`](https://github.com/novis-lang/novis/commit/c24e6d838c03e2b578c9ee1284479afadc63e5e5))
- **debug**: the editor's panel shows the debug viewer, because the embed policy admits the desktop editor's window ([`ef50ba70`](https://github.com/novis-lang/novis/commit/ef50ba70d8aa9435e1858a9f5206d22b917c05a8))
- **diag**: the foreach help and the selector message say what is wrong ([`34b04c5c`](https://github.com/novis-lang/novis/commit/34b04c5c2cb8f1fdf0d92a9ae648fd8ce975b36d))
- **hir**: a table's reads for a kept walk record like every other read ([`1329e7e2`](https://github.com/novis-lang/novis/commit/1329e7e2a52601a4beba32f12c0ca0563bc21344))
- **host**: a served request's context is made in its door's trace and draws no ids of its own ([`4e938f5d`](https://github.com/novis-lang/novis/commit/4e938f5d8080804a479b4b610618016555bdfe98))
- **ir**: a required file's script frame is named by its path, so a stored part calls the right file ([`000f9205`](https://github.com/novis-lang/novis/commit/000f92050cad10b8ce1e0017d941f43d47a9a21d))
- **ir**: an element write through a union runs the guard of the class that has one ([`c2940526`](https://github.com/novis-lang/novis/commit/c29405262e11b8ea6e17ca7c375c32246839b4b9))
- **lsp**: a change to a file a doc tag names checks again the files whose tags named it ([`1527542c`](https://github.com/novis-lang/novis/commit/1527542c8142c542f5fb761e0c8d8123b045ce09))
- **lsp**: a class query keeps every class it can list in use ([`a829db01`](https://github.com/novis-lang/novis/commit/a829db0185f165c7897c16e318871950aa081214))
- **lsp**: a file's record reads the classes below each class it dispatches through ([`512bc273`](https://github.com/novis-lang/novis/commit/512bc2736d7b2544df29dce8af46e242bb301bd6))
- **lsp**: a file's record reads the package and features of each class's file it answers from ([`87579dec`](https://github.com/novis-lang/novis/commit/87579dec52789abf70cd0e6c2ae02c2fe8c5f1dc))
- **lsp**: a file's record reads the restricted classes and routed methods its stored answers list ([`4dfce835`](https://github.com/novis-lang/novis/commit/4dfce835228b4acdd2a48a35e6a54625d87e544d))
- **lsp**: a link to a route in a left-out file is checked from its declarations ([`ca8d00c9`](https://github.com/novis-lang/novis/commit/ca8d00c9e8b4759bb22af3ae12658db56b6152ad))
- **lsp**: a property's row says whether its hooks read its own value ([`661eaeb1`](https://github.com/novis-lang/novis/commit/661eaeb1f08fdee6f179549e054dc5c3623f6f1f))
- **lsp**: a test folder's table is used only where it read the text the analysis read ([`8ba3e330`](https://github.com/novis-lang/novis/commit/8ba3e330fcf85381dd20c1ee87950ff07bbf3ab9))
- **lsp**: an event about a folder sends only the documents whose diagnostics changed ([`b8ca8797`](https://github.com/novis-lang/novis/commit/b8ca8797061412258aea12621621a00c03335279))
- **lsp**: editor reads and watched changes share canonical_key, and a missing require target is in the graph ([`48a7f485`](https://github.com/novis-lang/novis/commit/48a7f485c6b983629f0c749d7f68f07cc493ed3c))
- **lsp**: reach reads a value call's arity off the occurrence ([`6a2fbf35`](https://github.com/novis-lang/novis/commit/6a2fbf35072a792c3e6326723e8dc391f90b9824))
- **lsp**: reach says at least while a ClassInfo call or construct names a method at run time ([`503fafe3`](https://github.com/novis-lang/novis/commit/503fafe34fb6c5ad3f90aab61ceebe1f8267c4e8))
- **lsp**: the front parks once at start, so its heap steps at no later rest ([`d4b6bfde`](https://github.com/novis-lang/novis/commit/d4b6bfde9d32a4ef1e8c6ebeacdb0868f2d7b330))
- **nv**: a server compile with no record is a work-matrix cell, not a stop ([`721dd610`](https://github.com/novis-lang/novis/commit/721dd610996e06fb69b5f7b9c6b5670e5f2ce9c5))
- **nv**: a test-only module's #[path] names its file, and three tests read through nvs_repo ([`a36b48db`](https://github.com/novis-lang/novis/commit/a36b48db7df189a36ac70eab10e0e0b574f3c1e3))
- **nv**: serve-mem's raw client names the host it connects to ([`37bcf5a8`](https://github.com/novis-lang/novis/commit/37bcf5a8b6b24b711ea87e3659f6902a14ded4fa))
- **nv**: the naming check lists compressor and Zip::stream as members that only read ([`62a79e0f`](https://github.com/novis-lang/novis/commit/62a79e0f7460faf75756191b9d613f1a04de2aed))
- **pdf**: the PDF component's Document source imports nothing it does not use ([`8887a951`](https://github.com/novis-lang/novis/commit/8887a951f7d13e1710f537d1d071a548944d077f))
- **proofs**: --record-perf refuses a bench that is not above its floor ([`21b9004b`](https://github.com/novis-lang/novis/commit/21b9004bcd9ff18074ecacb86abb2ca8aa1c7f92))
- **proofs**: --record-perf times a program and its floor in turns ([`fdb3cbfb`](https://github.com/novis-lang/novis/commit/fdb3cbfb0b0e62bec60c944f76051a3e941340dd))
- **reflect**: Core\EnumInfo::cases checks its stamp against its unit's descriptions ([`fa22a63d`](https://github.com/novis-lang/novis/commit/fa22a63d9bc8bd03c10ca15f257bc272f1cf0766))
- **reflect**: a property path's array step fills every PropertyInfo slot ([`a4680201`](https://github.com/novis-lang/novis/commit/a46802019835b2519d5815f274d6078c438f9abf))
- **registry**: a request that writes waits for the database while a publish holds it ([`b7928c10`](https://github.com/novis-lang/novis/commit/b7928c101080eb9acaffad8cb7c01c3c06535ee2))
- **reload**: a server's round reads and hashes a moved file once, and the compile takes its text ([`c8d829e9`](https://github.com/novis-lang/novis/commit/c8d829e9ea08cdb1bb4d986d3d31390a5fabb7cc))
- **response**: a cut-off stream's log line names finish() as well as end() ([`8e286c7c`](https://github.com/novis-lang/novis/commit/8e286c7cddbc44d0ca0cc3abb90022abcc86df03))
- **restrict**: a class query is a use of each listed class's constructor ([`518778e5`](https://github.com/novis-lang/novis/commit/518778e50f2f467f9e1bb06812c17495fc7ba601))
- **runtime**: a class descriptor's pointer stays valid when a setter writes the descriptor ([`24400704`](https://github.com/novis-lang/novis/commit/24400704e2184f8683de55c644739cf523e3f137))
- **runtime**: a task reads the program's route and command tables ([`5df544a4`](https://github.com/novis-lang/novis/commit/5df544a44b9629454c6f66b8fbfe282952b34afe))
- **runtime**: after-response work leaves the connection's buffer idle ([`31c65853`](https://github.com/novis-lang/novis/commit/31c658534e7cbf037ea658813ccefd0009ca4f58))
- **runtime**: an old path never redirects to another site ([`ab6d8aab`](https://github.com/novis-lang/novis/commit/ab6d8aab92c738aa6acb14503cbe1533db77e15e))
- **runtime**: the server's limit reads each core's memory with its connections in one atomic ([`01481a58`](https://github.com/novis-lang/novis/commit/01481a586173d3df075c727de49ad95bdcaf1fd4))
- **server**: a WebSocket frame or message over its cap closes with 1009 ([`a58fefb4`](https://github.com/novis-lang/novis/commit/a58fefb4c9474ccb40709e02b42f45b18d03b7b9))
- **server**: a body cut before its Content-Length is answered 400 ([`9add20d4`](https://github.com/novis-lang/novis/commit/9add20d4b4727e36f0836ca2592355434a07b3f3))
- **server**: a connection closed for memory runs before the connections already ready ([`311bbe03`](https://github.com/novis-lang/novis/commit/311bbe03e617490c0df05042d88a374e30aacef3))
- **server**: a connection that takes a shed waits for the closes before it reads ([`fa6b7d08`](https://github.com/novis-lang/novis/commit/fa6b7d083cb75d113011936a55be8719ad97342f))
- **server**: a head one byte over MAX_HEAD_BYTES is a 431 however hyper read it ([`440c74af`](https://github.com/novis-lang/novis/commit/440c74af66b3a34e89278df6f76c68cab52bd01b))
- **server**: a ready server counts every core's tasks ([`543fb962`](https://github.com/novis-lang/novis/commit/543fb96252e57da2e01593ec967a5b09363a16c0))
- **server**: a refused head is closed after its answer, and the head byte and URI limits are tested one byte over ([`0072ef86`](https://github.com/novis-lang/novis/commit/0072ef864fc03087483e9f916b3dedcdb3562c61))
- **server**: a stalled body and an unread answer are closed at their own waits ([`25d60c86`](https://github.com/novis-lang/novis/commit/25d60c860e658e0cc191b3ed6f073699cc276d42))
- **site**: a viewer shot and the viewer demo read the token link from nvs debug link ([`f9b56f25`](https://github.com/novis-lang/novis/commit/f9b56f252f9fe06820c2322fe7939dbb89dc1e33))
- **site**: code-writes-fast is on the roadmap, and the testing pages and changes are stamped ([`23823159`](https://github.com/novis-lang/novis/commit/238231596ee2afa954ab81292cf40becf82b7bfd))
- **site**: every committed goal on the chain has a roadmap theme, and the tree is rendered and formatted ([`d208fe45`](https://github.com/novis-lang/novis/commit/d208fe456a6658512934da78ac312e056f486280))
- **site**: the taint check sends exit only once shutdown is answered ([`58c7d4e4`](https://github.com/novis-lang/novis/commit/58c7d4e459205ad5c313c9acfb75c697c21d66d5))
- **site**: the testing chapter counts hasKey as no call, and its change entry is faster ([`dacd1909`](https://github.com/novis-lang/novis/commit/dacd190965d8a7cc713838f476083670f16ca1f3))
- **stdlib**: FoundClass has its added-slot decision, and the call graph names its run-time query ([`9dbeabc8`](https://github.com/novis-lang/novis/commit/9dbeabc8de1ea230933e57e1f4588e08fc5624d2))
- **stdlib**: FoundClass is in the capability and ext tables, and the thin members have a third case ([`b980cb47`](https://github.com/novis-lang/novis/commit/b980cb4761ea9ede8c39529b6412f4ebf9db1945))
- **stdlib**: a closed file's lock is free while a starting program still holds a copy ([`76ac260f`](https://github.com/novis-lang/novis/commit/76ac260f0f1ee78b8a48d21eb4f085351f78b4ed))
- **stdlib**: a multipart part's header limit is the same at every chunking ([`cb566e1e`](https://github.com/novis-lang/novis/commit/cb566e1ee583f535587d0f51353724ee36d0fb35))
- **stdlib**: a sort, a heap and assertEquals throw before compareTo runs on an object of another class ([`f91906b4`](https://github.com/novis-lang/novis/commit/f91906b4aa048cb312298c18f6d2de0fe426947f))
- **test**: a conformance case killed at its deadline shows the end of what it printed ([`8289c961`](https://github.com/novis-lang/novis/commit/8289c961b7a9b606ecde4d05a2b16247116476a6))
- **test**: a failed assertCalled or assertNeverCalled redacts a secret argument ([`18d0b6cf`](https://github.com/novis-lang/novis/commit/18d0b6cf8b42d141c754e78f163c9d80208733c8))
- **test**: every context nvs test starts has the program's id ([`180c598f`](https://github.com/novis-lang/novis/commit/180c598f4a3335f193fbb92492f4c42f6e22e712))
- **test**: the error-path gate reads a Fault's message only inside its call's parentheses ([`dd44042d`](https://github.com/novis-lang/novis/commit/dd44042d9ed92b9cee04684b9d7596fcbe9ace0a))
- **tools**: a bench is over its budget only when its N rose without a reason ([`40b871cc`](https://github.com/novis-lang/novis/commit/40b871ccc9e9192514c5b396c143376f9edef592))
- **types**: a Core call that needs no capability allocates nothing ([`ef095ead`](https://github.com/novis-lang/novis/commit/ef095ead27d69002bd11e60440653ade6d117edb))
- **types**: a check that walks the classes above a class records each header it visits ([`1c3a5a63`](https://github.com/novis-lang/novis/commit/1c3a5a63c9499369bb09ea17f6ad9bc008ed6978))
- **types**: a class query row's matches entries are read with ->, and stage 3's seven tests pass ([`7d1429b8`](https://github.com/novis-lang/novis/commit/7d1429b88ba506f440670190f6cb8f015f814ee5))
- **types**: a deprecated parameter passed through a union receiver is W1003, and a route fold's call is too ([`4aeaddb5`](https://github.com/novis-lang/novis/commit/4aeaddb54b6cc699d97cd36266dce91c9de607b5))
- **types**: a deprecation read copies no name, and a cold code call is bounded at its recorded reads ([`4e44743a`](https://github.com/novis-lang/novis/commit/4e44743ab8686e3424833f5c3b3e13e22694bb3b))
- **types**: a diagnostic that points into another file reads its text, and the index queues those readers on an edit ([`6e3836ad`](https://github.com/novis-lang/novis/commit/6e3836ad13ebc9d0d9bc05e6bbaa14fb7aedd005))
- **types**: a lookup records each alias its expansion passes through, and every table a walk reads records its rows ([`bf7e8f0a`](https://github.com/novis-lang/novis/commit/bf7e8f0a045de25816b856064026d0ed1d77c835))
- **types**: a property of a value with no class is refused as an `inout` argument ([`b017f03a`](https://github.com/novis-lang/novis/commit/b017f03af3906437fc5b2ecc5816e45a191b9fc6))
- **types**: a restriction's digest covers the offsets of its use and replace values ([`3455ca27`](https://github.com/novis-lang/novis/commit/3455ca27d665d6fdf2c9ad1da6ae3fe67a893e2c))
- **types**: every table a file's check reads records its own reads, and a row read covers its file's use lines ([`de8ac098`](https://github.com/novis-lang/novis/commit/de8ac0986f0ebb194727b430b170c5768e368305))
- **vscode**: a build that lands as the source watch starts is noticed ([`30b86c7f`](https://github.com/novis-lang/novis/commit/30b86c7f414a352db0092c9696d6b05848a28fbc))
- **zip**: Writer::add throws for an empty or `.` folder and a control character ([`98a6ed1d`](https://github.com/novis-lang/novis/commit/98a6ed1d1a374339afa93137e44195d812638405))
- **zip**: an archive with a name that extracts to another name is refused ([`54ea40f2`](https://github.com/novis-lang/novis/commit/54ea40f2cf64bca65d93d0f7bc1aac5735ac9fcb))

#### Performance

- **cache**: a body edit shares the descriptors of classes that reach compiler-written code ([`b12163ac`](https://github.com/novis-lang/novis/commit/b12163ac7f1a66f198c0475cddbbb833b7aafd3f))
- **cache**: a kept file whose pieces did not move is found by its first piece and hashes nothing ([`01f911c8`](https://github.com/novis-lang/novis/commit/01f911c84238bad60df065ee5a4822560ff3772f))
- **cache**: a kept file's code is shared after checking only the addresses that can move ([`47a4a9f9`](https://github.com/novis-lang/novis/commit/47a4a9f9b9ed107d4b0b262d91869a4583883dd2))
- **cache**: a load reads its stored entries on up to eight threads ([`a09ce53e`](https://github.com/novis-lang/novis/commit/a09ce53e02d331f299838db53efef02121e26ce2))
- **cache**: a reused piece is shared under its name, and copies and placement rows are counted ([`7d7425c8`](https://github.com/novis-lang/novis/commit/7d7425c872127c2bcb3844e9be185404b7fbac8d))
- **cache**: a version's call table is kept and only a changed file's rows are written ([`e485c1f1`](https://github.com/novis-lang/novis/commit/e485c1f1f28a93dbab3cf2b2ddfbc2de8225c3d4))
- **cache**: each entry reader pins itself to its own CPU of the process's set ([`e94e43b5`](https://github.com/novis-lang/novis/commit/e94e43b5a9ce6a995d76c0a8aff3efa115628fca))
- **cache**: each placed file keeps the literals it reaches, so kept code walks no relocation for them ([`9b18a7bf`](https://github.com/novis-lang/novis/commit/9b18a7bfe4d5b1c7df3a42da609e6406c6883209))
- **cache**: kept entries share a base, and a compile keeps its layouts and descriptions without a copy ([`045abcb6`](https://github.com/novis-lang/novis/commit/045abcb6a05214404dcfc8f95cb893831746e9c3))
- **cache**: kept pieces are a shared base and an overlay of each edit's pieces ([`e1287a7a`](https://github.com/novis-lang/novis/commit/e1287a7add4cd39000a627162807b3b2e54b5055))
- **cache**: kept pieces are found by the name each piece has, so keeping them copies no name ([`40abb196`](https://github.com/novis-lang/novis/commit/40abb196dddee31065d4e8c22fa63ad0d9feee71))
- **cache**: placement builds no address map and only a placed file's line symbols ([`5bc6feea`](https://github.com/novis-lang/novis/commit/5bc6feeaa9a61c228815b8e8c89a9ef3eabe3feb))
- **cache**: reused= counts only the functions a placement copies, so a kept file counts none ([`f7ac5b2b`](https://github.com/novis-lang/novis/commit/f7ac5b2bf34f0e88b35acd48f0d22fe09090bbc4))
- **classes**: PropertyChangeObserver has its perf record, and the class and type chapters are measured again ([`c9608fca`](https://github.com/novis-lang/novis/commit/c9608fca8eac02ae48cab9f6b55143dde0fb5426))
- **cli**: a background compile stats each file it read once, in the compare before the swap ([`bcb16a4d`](https://github.com/novis-lang/novis/commit/bcb16a4dbdca971be35b763303d9d492bba9c619))
- **cli**: a check stats each file once before its compile, and the settle wait reads its newest stamp ([`72f14270`](https://github.com/novis-lang/novis/commit/72f1427077a635d4aa677495b1913f77f2bd9b67))
- **cli**: a reload replies at the swap, and a pass takes again a compile the compare threw away ([`b745780b`](https://github.com/novis-lang/novis/commit/b745780b7814c3824eb4049809bd1ab918151bf8))
- **cli**: a server takes its kept walk after two looks and encodes its manifest after the swap ([`6ea61a8a`](https://github.com/novis-lang/novis/commit/6ea61a8ac45807700b760169cfca98db530f6749))
- **cli**: a watched round stats only the event's paths before its compile ([`d095bc01`](https://github.com/novis-lang/novis/commit/d095bc01137c6b32e167a3effdf92dce2cf08c30))
- **cli**: a watcher event stops and checks only the programs that read its paths ([`61049cb1`](https://github.com/novis-lang/novis/commit/61049cb1c0b7141ad8246852bd672441d6cc5124))
- **cli**: an owed manifest keeps the lowered program's load view and no lowered IR ([`2ed37c84`](https://github.com/novis-lang/novis/commit/2ed37c8461cccc9bc19ed9d42666c874562ec949))
- **cli**: each way of starting a program keeps its own whole-program manifest ([`cd8d1177`](https://github.com/novis-lang/novis/commit/cd8d117738b9c40091f7a6314b750f6de689c567))
- **cli**: the steps line splits a server compile's rest into the pieces, bind, manifest, parts and free steps ([`7f14fcd7`](https://github.com/novis-lang/novis/commit/7f14fcd73ab2e64e21b20a0cf76e916bb83ce627))
- **codegen**: a class digest hashes its parts through Hash, not Debug text ([`7ed4ef29`](https://github.com/novis-lang/novis/commit/7ed4ef2930b216fb5617d3d66617538f3ca264f9))
- **codegen**: a class's layout digest is one hash update, and kept code is found by name ([`bd9095b4`](https://github.com/novis-lang/novis/commit/bd9095b4d4219d78c111dddaadf834cd76a0eba4))
- **codegen**: a piece's code and relocations are shared, so a reused piece renamed for a program copies none ([`f56dba21`](https://github.com/novis-lang/novis/commit/f56dba21aeac255a1f09ee65984f42253cf39edc))
- **codegen**: a placed unit finds a function through its code and builds no entry or shape map ([`a241e7cc`](https://github.com/novis-lang/novis/commit/a241e7cc18996270f81b5522718d35c4810b6e96))
- **codegen**: a reload shares each class descriptor whose class and files did not move ([`0115ce55`](https://github.com/novis-lang/novis/commit/0115ce553483b5ecc0e5b78920d44c30a624ab31))
- **codegen**: a reused function's record copies no string, and an object unit names no base ([`d14cf8b3`](https://github.com/novis-lang/novis/commit/d14cf8b3c056586d4568fc6a03b0af6d45e9dece))
- **codegen**: binding spells a method row's label in one buffer and moves each label into the unit ([`db8f5310`](https://github.com/novis-lang/novis/commit/db8f53102e490e1b6b74084b251989187b5a1fdb))
- **codegen**: code placed through the call table declares a function only when its body is emitted ([`f2037c5b`](https://github.com/novis-lang/novis/commit/f2037c5bae8c9920d3f0d7d6c3654a3e27372354))
- **ir**: Core\Arr::hasKey lowers to one ArrayHasKey array read ([`ec000a3f`](https://github.com/novis-lang/novis/commit/ec000a3f39f1d4b94038a38cf7f4e9a62c35bc75))
- **ir**: a lend whose callee and callers are all lowered now keeps the reuse ([`33614009`](https://github.com/novis-lang/novis/commit/33614009c074705dfbb5575a8438902637be8bdd))
- **ir**: a nested unset removes its entry where the row is stored ([`0482d88e`](https://github.com/novis-lang/novis/commit/0482d88e4015fb7d236d654731058fa81cd51b8a))
- **ir**: a reused function shares its stub record, and a reload clones no lowered part ([`82ca2bb6`](https://github.com/novis-lang/novis/commit/82ca2bb66bf6c184a20d3d869116c8a0974f2ac5))
- **ir**: the copy and query site tables take each file's text hash the read already made ([`1ea91155`](https://github.com/novis-lang/novis/commit/1ea91155211c21eb5d29b450ac4b69c32889aeee))
- **lsp**: a body edit updates one file's text in the kept surfaces ([`b90ce371`](https://github.com/novis-lang/novis/commit/b90ce371b52c168b4f4b499926ca0f70c43007cc))
- **lsp**: a check after a refit compares only the files whose reads could move ([`34d8e2bb`](https://github.com/novis-lang/novis/commit/34d8e2bbc3db0bd88fc5e7f79923e2e4ee0f2213))
- **lsp**: a recorded name is made once per thread, and a lineage read allocates nothing ([`fb1c0e54`](https://github.com/novis-lang/novis/commit/fb1c0e54ea94315b68f02ab7edb9130a687040bf))
- **lsp**: a refactoring's check analyses each indexing entry once, not every reader ([`1092f079`](https://github.com/novis-lang/novis/commit/1092f07953d9fa4738e2b86fb6048c55f7c6599c))
- **lsp**: an index worker frees its job before it sends the result ([`d2fae7de`](https://github.com/novis-lang/novis/commit/d2fae7dec2ba3cb4ef620266b60b6d9986a3772e))
- **lsp**: every member name the check and the index spell is one allocation per thread ([`de705af5`](https://github.com/novis-lang/novis/commit/de705af54a4cf9688b865ed99d7dcec8e3ebe2b2))
- **placement**: a reload looks up only the call-table symbols whose value moved ([`adf9dd98`](https://github.com/novis-lang/novis/commit/adf9dd98a53378f6667e0a69cff81afd3712cc13))
- **proofs**: the chapters the close rendered again are measured on the release binary ([`354d0fa2`](https://github.com/novis-lang/novis/commit/354d0fa2e03a570e08d260a5da7716b263a87ddf))
- **proofs**: the class query's features and its chapters are measured on the release binary ([`a35e2d5c`](https://github.com/novis-lang/novis/commit/a35e2d5ce5bbc144cf89bd9f9f4a178ebd779978))
- **proofs**: the programs and attributes chapters' 18 figures are recorded again ([`8b8cf927`](https://github.com/novis-lang/novis/commit/8b8cf927eea52aa2d2e81a293cf5fb20d5826472))
- **proofs**: the programs and attributes chapters' 18 figures are recorded on the formatted blocks ([`eff98477`](https://github.com/novis-lang/novis/commit/eff98477e57a524270ef3150d1825c8290999067))
- **proofs**: the testing chapter and Core\IO features have current perf figures ([`296ef4c5`](https://github.com/novis-lang/novis/commit/296ef4c547662fd0521ec60d777c1e3051f3702c))
- **proofs**: the types, classes and testing chapters have current figures ([`4fb10d39`](https://github.com/novis-lang/novis/commit/4fb10d3985deb4b62633254a59353f331e206c02))
- **reflect**: a new unit shares the description of every class that did not change ([`1a6e8624`](https://github.com/novis-lang/novis/commit/1a6e86248c3ca7f6ac674b3545b9b8bcef9fd658))
- **reload**: a background compile looks at no path its round confirmed, and a server row is bounded by its trace ([`eaed9f2a`](https://github.com/novis-lang/novis/commit/eaed9f2aeb051d97f9a9935b7c77871ded6c0a9c))
- **reload**: a reload wakes the source check once ([`624b11fe`](https://github.com/novis-lang/novis/commit/624b11fe4eb28d2ee3b9004fa7740759f271e970))
- **reload**: a round hashes each file's text once, and a kept text not at all ([`6d771ea2`](https://github.com/novis-lang/novis/commit/6d771ea2166797694b300ebb94381318411996d3))
- **reload**: a watched edit's settle pass stays narrowed, and a joined swap is logged once ([`47a954f3`](https://github.com/novis-lang/novis/commit/47a954f3365963919adbe003eca2ad35ee12aadb))
- **reload**: a whole look stats a path two traces share once ([`2d6dc5fd`](https://github.com/novis-lang/novis/commit/2d6dc5fd2c407e7febf0280f1504c9f28cfb9f52))
- **runtime**: a method row shares its name and parameter lists, so binding a unit copies no string ([`8d8c566f`](https://github.com/novis-lang/novis/commit/8d8c566f4170bdfccf79921b1f5668778dec4a47))
- **runtime**: a reorder gathers its entries in order and waits on no swap ([`f95cd4ed`](https://github.com/novis-lang/novis/commit/f95cd4ed54281e5bdcf41eed5c50cd68d0416a5b))
- **runtime**: a reorder of up to 64 entries allocates nothing ([`266f17eb`](https://github.com/novis-lang/novis/commit/266f17eb60f68a248401740d3f31e05a4dce8443))
- **runtime**: a unit's descriptions are cut from 64 KiB chunks, one allocation per chunk ([`3b9c8e43`](https://github.com/novis-lang/novis/commit/3b9c8e432224df8a50c4e24112045fdfcddca7ba))
- **runtime**: many cookie reads split the head's cookie pairs once ([`6e27d577`](https://github.com/novis-lang/novis/commit/6e27d5774acc77ca9dcb89f8630f601c30eaa708))
- **scaling**: the reload ladder adds a comment edit beside the body edit ([`396cba9d`](https://github.com/novis-lang/novis/commit/396cba9dd4ed93dd3f6dee26a2970a60161d7443))
- **serve**: a load from the store keeps each file's stamp and text, so the first check after it reads no file ([`5cad490f`](https://github.com/novis-lang/novis/commit/5cad490fdca12429afd883f0178c87dda36120a5))
- **serve**: a load from the store keeps its texts off the first request's path ([`72ba8531`](https://github.com/novis-lang/novis/commit/72ba853178a8ca1a2dd01f7073c68e071914f55e))
- **serve**: a reload's compile reads and hashes only the files that moved ([`ddc86c28`](https://github.com/novis-lang/novis/commit/ddc86c286050b8ce539f67eed96c4a702d4b0606))
- **stdlib**: a shared class descriptor takes its description with no key pass ([`04bd231f`](https://github.com/novis-lang/novis/commit/04bd231fd3ede15b52bebc9567161403a919b7a7))
- **stdlib**: the 568 members OwnedValue's conversion reached are measured again ([`0d93c9b2`](https://github.com/novis-lang/novis/commit/0d93c9b2e2be8546ffdbe91fa9517872e050229f))
- **steps**: the steps line names the kept lowering and the load view apart ([`2c83a2b4`](https://github.com/novis-lang/novis/commit/2c83a2b498ec771919c3c74803337103a797c51a))
- **test**: a watched pass reads and parses only the files that moved ([`8daa4e1f`](https://github.com/novis-lang/novis/commit/8daa4e1f21b7728fdc6fb6697f39405585aee319))
- **test**: an ordering assertion on two objects allocates nothing when it passes ([`40de760b`](https://github.com/novis-lang/novis/commit/40de760b1d21c5f14c96b72e8d4074f10ea917fd))
- **test**: the benches of the new assertions and the node lookup have their sizes, shares and records ([`2f3fd8b9`](https://github.com/novis-lang/novis/commit/2f3fd8b9a7883aed7074829aa4e93bc5c19ec9f4))
- **types**: a check's copy of a kept file's output leaves out its reads ([`50333125`](https://github.com/novis-lang/novis/commit/50333125ef4dc0b9d3c9a0863d760d8bb8c4dd96))
- **types**: a file read from the disk takes its base folder from its kept path ([`98d66900`](https://github.com/novis-lang/novis/commit/98d66900e687114a12b3e017991fd737844c7e74))
- **types**: a kept session lays out only the classes whose rows or chain moved ([`6a467d77`](https://github.com/novis-lang/novis/commit/6a467d77d39b3f978c023da869d3582de22a4438))
- **types**: route rows are built only for a left-out file that a link names ([`010ae5d5`](https://github.com/novis-lang/novis/commit/010ae5d5faeda0ef8ad4166426d89dd038643578))
- **types**: the program's expression table shares each kept file's facts ([`35266fba`](https://github.com/novis-lang/novis/commit/35266fba75e1c907da2b9ff84f030bf168260990))
- **zip**: every Core\Zip writer member has a perf record ([`5cacd5b6`](https://github.com/novis-lang/novis/commit/5cacd5b68b7f8551670c40756a32906aa3b57228))
- **zip**: stream's scale bench ramps across chunks, and stream and extract are measured ([`fc1d0047`](https://github.com/novis-lang/novis/commit/fc1d0047a1e63ebeebfa6f7e16226612df7aa2ae))
- **zip**: the reader's scale benches build their archives with Core\Zip::createForFile ([`81d0340c`](https://github.com/novis-lang/novis/commit/81d0340cd6d3d32e39f4b20648c4293d0e5a6101))

#### Formatter

- **fmt**: the expression table's span readers are rustfmt-clean again ([`369fe3ce`](https://github.com/novis-lang/novis/commit/369fe3ce545c911790993c04ee7738debba7ede5))
- **fmt**: the parse cache and the source sites are formatted by rustfmt ([`f254d307`](https://github.com/novis-lang/novis/commit/f254d307c1d7c4fb501c3d65de3c31d52ed25b5e))
- **fmt**: the tree is rustfmt-clean again ([`7a6e4794`](https://github.com/novis-lang/novis/commit/7a6e4794f13ff5511e976a435cc4e7254612ef2a))

[Full changes](https://github.com/novis-lang/novis/compare/v0.0.8...v0.0.9) — 659 commits.

## [0.0.8] - 2026-12-14

### Security fixes

- A `#[Db\Derive]` class can now have an `array<?T>` property, which reads a `NULL` element of a PostgreSQL array column as `null`. Before, a `NULL` element was also accepted in an `array<T>` property. Now it throws an error that names the column and the element's position. Write the property as `array<?T>` when the column can have `NULL` elements.
- The VS Code extension starts only in a folder you trust. A folder can choose the `nvs` binary with the setting `nvs.path`, so VS Code asks you first. The status item shows the path of the binary and the time it was built.
- The extension asks the server for the secret values of a file. When that request fails, the extension sends it once more. If the second request fails too, the status item says that the secrets in the file are not hidden.
- A control character is an invisible character, such as a line break. In the message of a `Core\Mail\SendError`, each one that the mail server wrote is replaced with `�`. `Core\Mail\Address::of` throws an error for an address with a line separator (U+2028 or U+2029) or a character that changes the text direction.
- The queue stores a job's error message with each control character replaced by `�`, so the message prints as one line. If an error asks for a wait shorter than 1 second or longer than 1 day, the queue waits 1 second or 1 day.

### Breaking changes

- `==` now compares two `Core\Queue\Id` values by the job they name. The `Id` that `push` returns is equal to the `id()` of that job in `jobs`, and to the result of `Core\Queue\Id::parse` on its string. An `Id` is a fixed value, and code cannot add a new property to it. Compare two ids with `==`. To keep more data with an id, write a class of your own that has the `Id` as a property.
- On MySQL and MariaDB, a new `instant` column is now a `DATETIME(6)` that contains UTC. Before, it was a `TIMESTAMP`, which ends in 2038. An existing `TIMESTAMP` column is not changed, and the plan for it is empty. Your schema needs no change. Set `time_zone = "UTC"` in the `[db.<name>]` block to bind a `Core\Time\Instant` to the new column.
- `Core\Reflect\AttributeInfo::fields` now returns every field of the attribute as an array. The keys are the field names, and the values are the field values. Write `Core\Arr::keys($attribute->fields())` for the list of names.
- Six options have longer names, and the old names do not compile. `maxOutput` becomes `maximumOutput`, `maxDepth` becomes `maximumDepth`, `maxAge` becomes `maximumAge`, `maxDuration` becomes `maximumDuration`, `maxMessage` becomes `maximumMessage`, and `tlsMinVersion` becomes `tlsMinimumVersion`. Write the full name, for example `{ maximumDepth: 64 }` in place of `{ maxDepth: 64 }`.
- A method reference such as `Core\Html::fromSource` no longer compiles, because a call through it has no written reason. A reason must now contain at least one letter or digit, so a reason of spaces or punctuation does not compile. Call the method directly, or inside an anonymous function, and write a reason with words in it.
- An `autoload` line in a package's own files may now add only `code` and `links`. If it adds `routes`, `commands`, `tests` or `discoverable`, the result is the error `E0668`. A `prefix` that starts with `Core` is now the error `E0327`. Delete `routes`, `commands`, `tests` and `discoverable` from the package's `autoload` line. The program that uses the package adds them on its own `autoload` line.

### New

- `Core\Test::answerProcess($path, {stdout, stderr, exitCode})` gives a command a fake result in a test. After the first call, `Core\Process::run` and `Core\Process::spawn` start no program in that test and return the result for the path. A command with no result throws a `LogicError`.
- `Core\Test::sentCli()` returns each command the program ran after the first `Core\Test::answerProcess` call, in order. Each `Core\Test\SentCommand` has `path()` and `argv()`, the path and the arguments the program passed.
- `retryAfter` now reads the two older HTTP date forms too: `Wednesday, 21-Oct-26 07:28:00 GMT` and `Wed Oct 21 07:28:00 2026`. For a date, the wait is the time from `Core\Time::now()` until that date. In a test with `#[Test(at: ...)]`, that is the test's fixed time.
- `Core\Reflect::thisMethod()` returns the name of the method that contains the call, such as `save`. In an anonymous function, it returns the name of the method that contains the function. For the class name too, write `self::class . '::' . Core\Reflect::thisMethod()`.
- `Core\Db::statementCount()` returns how many database statements the current request has run. A transaction also counts its `BEGIN` and its `COMMIT`, and a task's statements count when it ends. A test can use it to check that a page runs one query and not one per row.
- You can now bind a `Core\Time\Instant` as a query parameter. It is sent as UTC, with microseconds, on all five databases. When the connection's `time_zone` is not `UTC`, the bind throws a `LogicError` that names the `[db.<name>]` block.
- `Row::instant` now also reads a column with no time zone, such as `DATETIME`. The value is read in the zone that the connection's `time_zone` setting gives, and the result is that moment as an `Instant`.
- A class property of type `Core\Time\Instant` can now read a column with no time zone, such as `DATETIME`. The value is read in the zone that the connection's `time_zone` setting gives.
- A schema can now give a time column its digits of a second, from 0 to 6: `datetime(3)` or `instant(6)`. A bare `datetime` or `instant` uses the database's default.
- On MySQL and MariaDB, a `text(n)` column up to 16,383 characters is now a `VARCHAR`. A `TEXT` column reads back as the number of characters it can contain.
- `nvs code outline <file>` lists the classes, functions and other declarations of one file. `outline` now reads only that file. Before, it read the whole project to build its index first.
- `Core\Request::queryString` returns the text after the first `?` of the request, exactly as it arrived. It is not decoded, so `%20` and `+` stay as they are. A request without a query gives `""`.
- `Core\Request\Mount::name` returns the `name` of the mount a request came through, or `null` when the mount has no name. One program that is served through two mounts can use it to tell them apart.
- `Core\Test::request` has a new option `mountName`. It gives the test request the name of its mount, and `Core\Request::mount()->name()` returns it. You need `mount` to give `mountName`.
- A `[[server.mount]]` block can have a `name`, such as `name = "admin"`. A name has ASCII letters, digits and `_`, and two mounts cannot have the same name. The server checks this when it starts and when it reloads.
- A `#[Core\Json\Derive]` class can now have an `array<?T>` property, such as `array<?int>`. An encode writes `null` for a `null` element, and a decode keeps it.
- A `#[Core\Json\Derive]` class that writes its own `fromJson` method now gets only the generated `toJson`. The constructor of such a class no longer needs a parameter for each property.
- `Core\Reflect\AttributeInfo::field` now returns every value an attribute can have: an array, an anonymous object, an enum case, a class constant and `Foo::class`. Each value is the value `Core\Attributes::get` gives for that field.
- `Core\Reflect\ClassInfo::constant` now returns a constant whose value is an array, an enum case, a class or another constant. It returns the same value as a normal read of the constant. A constant whose value is a calculation, such as `20 * 1024`, still throws a `LogicError`.
- `Core\Reflect\ConstantInfo::hasValue` now returns `true` for a constant whose value is an array, an enum case, a class or another constant. It returns `false` only for a calculation, such as `20 * 1024`.
- `contains`, `startsWith`, `endsWith`, `countOf`, `before`, `after`, `afterPrefix`, `beforeSuffix` and `split` now take the options `ignoreCase` and `ignoreCaseByLetter`, as `indexOf` does. For example, `Core\Str::contains('Hauptstraße', 'STRASSE', { ignoreCase: true })` is `true`. The compiler now gives the warning `W1040` for `Core\Str::contains(Core\Str::lower($name), 'Admin')`, because the result is always `false`.
- `Core\Http\Response::retryAfter` returns the wait that the reply's `Retry-After` header asks for, as a `Core\Time\Duration`. It reads both forms of the header, seconds and a date. After an HTTP 429 reply, a queued job can throw `Core\Queue\TryLater` with this wait, and the queue runs the job again after it.
- `Core\Queue::jobs` returns the jobs of one queue in one state, newest first, at most 1000 at a time. `Core\Queue\JobStatus::id` returns the id of a listed job. Both need the `queue.purge` capability, the same permission that `Core\Queue::purge` needs.
- `Core\Queue::retry` runs a dead job again, with its attempts at zero. A job is dead when it used all its attempts, or when it threw `Core\Queue\GiveUp`. `retry` needs the `queue.purge` capability, and it returns `false` when no dead job has that id.
- `nvs queue list --state dead` prints the dead jobs of a queue, one line each, with the first line of the last error. A job is dead when it used all its attempts, or when it threw `Core\Queue\GiveUp`. `nvs queue retry <id>` runs a dead job again.
- A queued job that fails with a database deadlock now waits at least one second before it runs again. A deadlock usually passes when the other transaction ends.
- Under `nvs test`, `Core\Queue::push` no longer writes to the database. `Core\Test::pushedJobs` returns each job the test pushed, in order. A push with a `key` that an earlier job of the test has returns that job.
- New connections now spread over every worker of `nvs serve`. A worker takes no new connection while it has more open connections and running queue jobs than the average. When requests arrive one at a time, one worker serves them all.
- `nvs serve` now spreads the `[queue] workers` over every CPU core. Before, every queue worker ran on the first core. When `nvs reload` changes `[queue] workers`, each core starts or stops its own queue workers.
- An error about a value of the wrong type uses the type name you write in code, such as `a string`. Before, some errors said `a value of type string`, and `Core\Bytes::pack` said `a Str`.
- When the compile cache is larger than `opcache.file_cache_max_size`, the entries that no run used for the longest time are removed first. Before, the oldest written entries were removed first, also when a run read them every day.
- `nvs meta --json <entry>` gives each property of your program a `type` key, and each method `params` and `returns` keys. A tool that writes types for another language can read them from these keys. It no longer has to parse `signature`.

### Faster

- `nvs run` starts an unchanged program without checking or compiling its files again. After you change the body of one method, `nvs run` checks and compiles only the file with that method.
- `nvs test` starts an unchanged program without checking or compiling its files again. After an edit, it checks the file you changed and the files that use a class or function from it.
- `nvs serve` starts an unchanged program without checking or compiling its files again. After an edit, it checks the file you changed and the files that use a class or function from it.
- `nvs build --compile` builds an unchanged program without checking its files again. The new `--count` option prints one line with how much work the compiler did.
- `nvs check` checks only the files that changed or that use what changed, also when you check a folder. `nvs check --count` now also prints `lowered=`. It is the number of files that `nvs check` compiled to find more warnings.
- `nvs meta --json`, `nvs doc`, `nvs build --openapi` and `nvs config check --program` use the results that earlier commands saved in the compile cache. They check only the files that changed.
- `nvs fmt` formats files on every CPU core. It still prints the files in path order.
- `nvs code outline`, `nvs code show` and `nvs code refs` read only the file you ask about when no file changed. After you change the body of a method, they read only a few files.

### Fixes

- `Schema::fromArray` now throws a `LogicError` for a key it does not know, such as a misspelled `nulable`. The message names the key, its table and the keys that are allowed. Before, the key was ignored.
- `nvs code` saves an index, a list of every name and where it is used, in the folder where Novis keeps its data. When that folder cannot be written, it now uses your cache folder, such as `~/.cache/nvs`, and prints one line with both folders. The first run on a project, before it has an index, now reads each file one time and uses less memory.
- `nvs check` now uses less memory on a large program. It reads each file one time, and it looks for warnings in one file at a time.
- `Core\Program::implementing`, `implementingWith` and `constructors` find every class that implements an interface or extends a class. When the number of these classes doubles, their work now doubles too. Before, it grew four times.
- The `W1040` warning now says that a `!=` comparison is always true, and that a `==` comparison is never true. `nvs check --fix` no longer offers the `I1001` fix where it would delete a comment.
- A request that uses almost all of its `[limits] memory` value now collects garbage less often. Before, such a request collected garbage almost every time it allocated memory, and it ran much slower.
- `nvs registry key` now writes the key file in one step, so the file never contains part of a key. It creates a missing folder that only your account can read, and it does not write over a file that exists.
- `nvs check` of one test file now finds a class that another file in the same test folder declares. It also finds a class from a file that another test file requires. Before, it reported that the class is not declared, although `nvs test` of the folder passed.
- The editor and `nvs code` now find a class that another file in the same test folder declares. Before, the editor showed an error in a test file that `nvs test` of the folder passed.
- Two pushes with the same `key` at the same moment now both return the one pending job. Before, one of them could throw an `IOError`, and its job was lost.
- A job script now gets its arguments when they are nested up to 1024 levels deep, the limit `push` accepts. Before, arguments nested more than 512 levels deep reached the script as `null`.
- Before, the first request to a program that was not compiled yet stopped the other requests on its CPU core until the compile ended. Now the other requests keep running. The memory and CPU time of that compile no longer count against the `[limits]` of the first request.
- Many requests that save a session at the same time no longer wait for seconds. Before, some of their session changes were also lost. This happened with the default session store, which keeps sessions in a SQLite file.
- When a session change cannot be saved, the visitor now gets your error page with status `500`. A streamed response is sent in parts while the program runs. Its status is already sent, so the error is only written to the log.
- Many requests that call `Core\Queue::push` at the same time on a SQLite queue no longer fail with a `Deadlock` error. A worker that takes jobs from the same queue at that time no longer waits for seconds.
- Many `runTransaction` calls at the same time on one SQLite file now all commit. Before, some of them failed with a `Deadlock` error after a long wait.
- One request can keep a worker busy for longer than `[server] watchdog_margin`. The next requests on that worker no longer get `503`, and the server answers them as usual.
- `nvs meta --json`, `nvs doc`, `nvs build --openapi` and `nvs config check --program` now load the extensions in `nvs.toml`. A program that calls an extension now compiles with these commands, as it does with `nvs run`.
- When you replace the `nvs` binary while `nvs lsp` runs, the language server asks the editor to restart it. A message to the server that is longer than 256 MiB stops the server with an error.
- If the language server cannot watch a folder for changes, it writes one message to the editor's log. It then compares the files on disk with what it read, when it is idle and before a refactoring. The server now also sees a renamed folder, a changed `.nvsx` file and a changed included settings file.
- `nvs code` writes each file of a refactoring whole. If one file cannot be written, no file is changed, and the error names that file. A file keeps its permissions.
- A refactoring that would change a file of a package that `nvs pkg` downloaded into `vendor/` changes nothing, and the error names that file. This is true for `nvs code` and for the rename and the commands in the editor.
- The server crashed when a function you passed to `Core\Task::all`, `Core\Task::map`, `Core\Html::later` or `Core\Task::runAfterResponse` called another function of your program. This happened in development mode, or with `incremental = true` in `[opcache]`. These functions now run correctly.
- A reply about one full mailbox no longer pauses every send of the account. Only a reply that asks the sender to slow down pauses it: `421`, `451`, or a status code `4.7.x`.
- When the server uses more CPU cores than `connections` in `[mail.<name>.limits]`, each send closes its mail connection when it ends. So a send on another core gets a free connection. Each limit holds when sends run on many cores at the same time.
- `nvs update-check` deletes the folder `telemetry` in the data folder (`.nvsdata` beside the `nvs` binary). Version 0.0.6 counted there how often you used each command, and no later version reads it. If you do not run `nvs update-check`, you can delete the folder yourself.
- When a `class<T>` value goes to or from a `spawn script`, the script that receives it now uses its own class with that name. If that script has no class of that name, an error is thrown. Before, the receiving script could build an object with the properties of the other script's class.
- `Core\Queue::push` throws an error for a `class<T>` value anywhere in the job's arguments, including the result of an object's `toJson` method. The message says to convert it with `as string`. Before, a `toJson` method could store such a value in the job.
- An `is` test for an array or an object shape that contains a `class<T>` type does not compile, with error `E0867`. The same `as` for an object shape gives error `E0711`. Before, the compiler crashed on these tests.
- `nvs cache gc` and `nvs cache clear` also delete temporary files that are older than one hour. A compile that stopped before it finished can leave such a file. Before, these files stayed in the cache folder.
- In 0.0.7, a `while`, `for` or `foreach` loop inside `foreach ($a as inout var $v)` could write `$v` into the wrong array. A copy of `$a` or a class constant could change. Now the write changes only `$a`.
- `Core\Arr::contains` returns the same result as a loop over the array for every number. Before, an array with a `float` larger than 2^53 could give a different result from the second search on.
- `Core\Arr::keyOf` returns the key of the first equal entry for every number. Before, an array with a `float` larger than 2^53 could give a later key from the second search on.
- In 0.0.7, `nvs serve` with `incremental` on could start from code compiled for an older version of a function in another file. Now a restart compiles the same code as a full compile.
- The log record of `Core\Task::runAfterResponse` output has at most 64 KiB of the output in its `output` field. The new `output_bytes` field is the length of the whole output. Before, one callable that printed a lot wrote one very long log line.
- `nvs serve` keeps a program loaded when a `[[schedule]]` entry names it. So a scheduled run starts on time and compiles nothing. Before, a scheduled program that no request used was unloaded and compiled again at its next run.
- On Linux, `nvs serve` logs once when a program is on a Ceph or AFS file system. These file systems do not tell the server when a file changes, so the server checks the files at a fixed interval. Before, the server did not log this.
- When 8 reloads already wait on one server, `nvs reload` prints that the server is busy, with the state `busy` under `--json`. The server keeps its other connections free for commands such as `nvs debug`. Before, waiting reloads could use every connection to the server, and `nvs reload` then said that the server did not answer.
- If the real class does not override a default method of the interface, `Core\Test::partial` runs that method on the partial. A call in it to a replaced method runs your callable. Before, the default method ran on the real object and called the real method.
- In `$db->queryAs<static>(...)`, `static` is now the class you called the method on. So a method of a parent class can return those rows as `?static`, and each row is an object of the child class. Before, `static` there meant the parent class, and the return did not compile.

### Internal changes

527 further commits: docs (369), test (78), chore (73), build (5), refactor (1), wip (1).

### Details

#### Features

- **cli**: a clean nvs run writes the program's manifest of every read, its tables and its load view ([`88793345`](https://github.com/novis-lang/novis/commit/887933453902f466b028f9b91226f00b93e0d40b))
- **cli**: a program's manifest of every read is a store payload that a check rehashes whole ([`a7328930`](https://github.com/novis-lang/novis/commit/a7328930d4246e4de5b82f2522703ec46aff3666))
- **cli**: an unchanged nvs build --compile starts from its manifest, and parses and checks no file ([`340366eb`](https://github.com/novis-lang/novis/commit/340366ebd89630ce592093922d04c108feba8c33))
- **cli**: an unchanged nvs run starts from its manifest, and parses, checks and lowers no file ([`5a3b15d7`](https://github.com/novis-lang/novis/commit/5a3b15d757dace8d46fac71d1ddf17e5c36379bd))
- **cli**: an unchanged nvs test starts from its manifest, and parses, checks and lowers no file ([`440c12aa`](https://github.com/novis-lang/novis/commit/440c12aa90523f26a4bfa38d9ef0b676bc3953eb))
- **cli**: an unchanged program's server start reads its manifest, and parses, checks and lowers no file ([`3d3ef55d`](https://github.com/novis-lang/novis/commit/3d3ef55d019d59e749aa9ebf68e0e3beb1abf48b))
- **cli**: nvs meta --json gives a program's properties a type and its methods params and returns ([`bc2d120d`](https://github.com/novis-lang/novis/commit/bc2d120de82906cee1adf23df27368b2e633cd86))
- **cli**: nvs queue list prints a queue's jobs in one state, and nvs queue retry runs a dead one again ([`c5caf761`](https://github.com/novis-lang/novis/commit/c5caf761d91768e0f2bf7b327af9ac692526bf4d))
- **cli**: nvs run after a body edit lowers only the edited file, from each other file's stored part ([`add3d8bf`](https://github.com/novis-lang/novis/commit/add3d8bf6e78367cbb2b0fd160a50eecb2e48b17))
- **cli**: nvs run and nvs build --compile check only the files whose recorded reads moved ([`42b7a1d4`](https://github.com/novis-lang/novis/commit/42b7a1d4fd0fe32d79f8159b84fa431b883be593))
- **code**: nvs code keeps its index in the user's cache folder where the data folder cannot be written ([`5233b354`](https://github.com/novis-lang/novis/commit/5233b35497d3437ea38fe69f4d7069d15ee620bf))
- **code**: nvs code outline reads one parse of one file and builds no index ([`a7977774`](https://github.com/novis-lang/novis/commit/a797777446aeb754621810b623cdbb048ab3f79e))
- **config**: a [[server.mount]] block takes an optional name, checked at boot ([`cba0db4b`](https://github.com/novis-lang/novis/commit/cba0db4b260bb817b0ecc448a024f9f33de1e18c))
- **core**: every option field that names a maximum or minimum spells it as a full word ([`e739f9ad`](https://github.com/novis-lang/novis/commit/e739f9addeca00612e9a89e1c3c0b2c503519b49))
- **db**: Core\Db::statementCount returns the statements the request ran, with its tasks' statements added as each ends ([`1bd1358d`](https://github.com/novis-lang/novis/commit/1bd1358dd483278df825e12f414b7d2a75b0c1ac))
- **db**: Row::instant and a derived Instant property read a zone-less column through the declared zone ([`3026b1e3`](https://github.com/novis-lang/novis/commit/3026b1e33eaf6a0b711bb8feaff2142a34d73ec7))
- **db**: Schema::fromArray throws on an unknown key, and an unknown type names its table and column ([`8232f8b5`](https://github.com/novis-lang/novis/commit/8232f8b5d52b51ef84e68fd926075f6ea20c8371))
- **db**: a Core\Time\Instant binds as UTC with microseconds, and a connection that is not UTC throws naming its block ([`7c69d87e`](https://github.com/novis-lang/novis/commit/7c69d87e73fac89a9422dcbfe3976b39da1e6d15))
- **db**: datetime(n) and instant(n) carry a precision, an instant is a DATETIME on MySQL, and TEXT reads its length ([`4e95f034`](https://github.com/novis-lang/novis/commit/4e95f0341f2ade084d55c8efa95c00d8cc75eff9))
- **derive**: a class that writes its own fromJson needs no constructor parameter per field ([`cab23137`](https://github.com/novis-lang/novis/commit/cab231378a4e0988fa09139a5831d5a64b965b73))
- **derive**: an array<?T> property is reachable for both derives and carries null per element ([`2bb559a4`](https://github.com/novis-lang/novis/commit/2bb559a4cdd555dd313837049d900714d2c64f41))
- **http**: Core\Http\Response::retryAfter returns the wait a Retry-After gives ([`a2d2c0a2`](https://github.com/novis-lang/novis/commit/a2d2c0a23f4e5a17de4d3692f687211c6f61bf0b))
- **ir**: a program's load view is stored whole, so a manifest hit needs no lowering ([`999eb254`](https://github.com/novis-lang/novis/commit/999eb25405082ddef9b23136550e1afed55db86c))
- **nv**: bun nv copies runs a test binary in many copies at once for several rounds ([`3cf3519e`](https://github.com/novis-lang/novis/commit/3cf3519e9889724b489e0c738efb6d925d548e92))
- **nv**: start-cost --callers matches a frame at any depth and skips a library trait's glue ([`e9f251ab`](https://github.com/novis-lang/novis/commit/e9f251ab900f567ab7d1405d11e6178318fd37ef))
- **nv**: start-cost --profile --large profiles the large program the start-cost tests bound ([`34ae1238`](https://github.com/novis-lang/novis/commit/34ae12387ede3fed6f0be4c358831a2f5a918a5c))
- **queue**: Core\Queue::jobs lists a queue's jobs and retry runs a dead one again ([`f99e288d`](https://github.com/novis-lang/novis/commit/f99e288dce0d66e7ffdc9eec7a331f960b48ad5e))
- **queue**: a deadlock or serialization failure in a job waits at least one second ([`7297dd17`](https://github.com/novis-lang/novis/commit/7297dd17c38286ba56dcf70e09f1cdbe46accbdf))
- **reflect**: field, fields and constant return every folded value ([`709c9f66`](https://github.com/novis-lang/novis/commit/709c9f66eca15d413753503b331792dc0ca4a250))
- **request**: Core\Request::queryString returns the raw text after the question mark ([`af341b25`](https://github.com/novis-lang/novis/commit/af341b255e84ac5920b44c4feffb92cb16e7c516))
- **request**: Core\Request\Mount::name returns the name of the mount a request came through ([`f89f1ef8`](https://github.com/novis-lang/novis/commit/f89f1ef8f25a7d29f99c57fc27cad8d148e3f991))
- **runtime**: a crash writes its signal, address, thread and stack to stderr and ends as before ([`5f357e97`](https://github.com/novis-lang/novis/commit/5f357e97c302e1df9a14eff1f7c55d7666f313eb))
- **runtime**: a growth test in a `blocks` build names the threads and sites that grew ([`38c88814`](https://github.com/novis-lang/novis/commit/38c888146d8da7864069d8b63ee2fc97621c633f))
- **serve**: a caller behind a cold compile or the request-compile gate parks on its core ([`53e8929c`](https://github.com/novis-lang/novis/commit/53e8929c9d4fc4d3d0da99ca85297820867d1e62))
- **serve**: a cold compile on a core runs as one job on its blocking pool, charged to the process ([`0661b43c`](https://github.com/novis-lang/novis/commit/0661b43ce0468edd90ddd8548d5e35513e61ac38))
- **serve**: the queue workers run round-robin over every core, and a running job counts in its core's share ([`9e0e1748`](https://github.com/novis-lang/novis/commit/9e0e17487e5c9c6f98a2aab59b419f5abf3a8468))
- **server**: a core accepts only while it holds at most its share of the load ([`f1d1f6d2`](https://github.com/novis-lang/novis/commit/f1d1f6d286c335595f39845b8b5584dcfa9eb887))
- **server**: a core parked over its share wakes when the watchdog reports a wedge ([`3bbcff4a`](https://github.com/novis-lang/novis/commit/3bbcff4aab97e48b561165ffd6a488270f0c54c1))
- **stdlib**: `==` compares two `Core\Queue\Id` values by their row, queue and token ([`0c1ee651`](https://github.com/novis-lang/novis/commit/0c1ee65135ca6849b21d484bdd1fcb0c060653fb))
- **stdlib**: `Core\Test::answerProcess` and `sentCli` have their feature proofs and reach the website ([`bd80a4fe`](https://github.com/novis-lang/novis/commit/bd80a4fefe8c503af909fbfb8fabb8350cfa4b2b))
- **stdlib**: `Retry-After` reads all three HTTP date forms, and `retryAfter` counts from the test's clock ([`e6ca5488`](https://github.com/novis-lang/novis/commit/e6ca5488f5c47348dbb9f849647f5369984808f3))
- **stdlib**: a test answers `Core\Process::run` with `Core\Test::answerProcess` and reads the commands with `sentCli` ([`99fa0e2a`](https://github.com/novis-lang/novis/commit/99fa0e2a8f3a2c572dd8b3768fa62c881f18702a))
- **stdlib**: a test answers `Core\Process::spawn` from `Core\Test::answerProcess`'s rows ([`686f9d31`](https://github.com/novis-lang/novis/commit/686f9d314bbd93ca310bc4934f436b8ff95b6144))
- **stdlib**: every Core\Str member that searches text takes both case options ([`ac5715fd`](https://github.com/novis-lang/novis/commit/ac5715fda9d136c6945116da75bae5f9b264ff6c))
- **test**: under nvs test a push stores nothing, and Core\Test::pushedJobs returns it ([`ac50ae2c`](https://github.com/novis-lang/novis/commit/ac50ae2c195aca5aeca10c94913668243502003c))
- **tools**: nv start-cost --large times a release run of the large program, cold and warm ([`2b21532a`](https://github.com/novis-lang/novis/commit/2b21532ac6da54bc1960d3a455d929663237706c))
- **tools**: start-cost --callers ranks one DHAT site's callers by blocks and by peak bytes ([`fd4aca0e`](https://github.com/novis-lang/novis/commit/fd4aca0e0146adc22ae724c199c6d9b7cb2d874b))
- **tools**: start-cost --code and --profile measure the cold index through nvs code refs ([`3e08b6bb`](https://github.com/novis-lang/novis/commit/3e08b6bb5c2d2e445b2eabd048cdd13754e39a7c))
- **tools**: start-cost --code times a cold and warm nvs code and check, and --profile ranks DHAT's sites ([`0bae00d4`](https://github.com/novis-lang/novis/commit/0bae00d4bac71422d2828d0df26d9e4dbebb4bfa))
- **types**: Core\Reflect::thisMethod is replaced by the name of the method that contains it ([`085c6c7f`](https://github.com/novis-lang/novis/commit/085c6c7f8ad7f7e1a0dc3aafa5f02fe6e2c01c4f))
- **types**: W1040 warns where a search of a case-mapped string can never match ([`c9753fc0`](https://github.com/novis-lang/novis/commit/c9753fc0bd90c7440c9d86d3a208065e7c2c2f27))
- **types**: attribute payloads and class constants fold in their scope for reflection ([`bcc6f20c`](https://github.com/novis-lang/novis/commit/bcc6f20cf8d62df059d7c305e3a20673363ffe4e))
- **types**: the route table crosses from its three stored inputs, with no expression table ([`b9d451a7`](https://github.com/novis-lang/novis/commit/b9d451a7fc13f2a9d3eb8111e0353a8792d3181a))

#### Fixes

- each channel's waker makes its lists when the channel is made ([`e0b8c460`](https://github.com/novis-lang/novis/commit/e0b8c46069a599870dd62c04fa12f4324d731cc7))
- every lock and channel is parking_lot's or crossbeam's, and none allocates at first use ([`028a74e6`](https://github.com/novis-lang/novis/commit/028a74e6028711ad026b1efa6baa7ece12380b39))
- the lock sweep passes the pre-push checks ([`f8c9e022`](https://github.com/novis-lang/novis/commit/f8c9e02245d66792d57690d56afcbcc0a9722975))
- the patched parking_lot_core makes its first table in static storage ([`c29d0f18`](https://github.com/novis-lang/novis/commit/c29d0f18b6fe58bb3773a09a4311515b64f09316))
- the patched parking_lot_core passes each futex argument as the kernel reads it ([`37ba108a`](https://github.com/novis-lang/novis/commit/37ba108ab621a132cfb44f5e1750c81b8c9e635c))
- **asan**: the SQLite transaction tests free their block, and a native callable's tables are suppressed ([`46aed795`](https://github.com/novis-lang/novis/commit/46aed7953187b3d561eb87117363a28706441bc1))
- **autoload**: a package's line adds code and links alone, and no prefix starts with Core ([`6f52cafe`](https://github.com/novis-lang/novis/commit/6f52cafe4ad0e4272c86bb8288cf1eb0e4e854a1))
- **cache**: the store deletes old temporary files, keeps what is read, and reads no file past its cap ([`589e08c7`](https://github.com/novis-lang/novis/commit/589e08c79ee94a429a86a9e8702827fa113ce8ab))
- **check**: W1040 says always true for != and no I1001 fix deletes a comment ([`d57dd2bb`](https://github.com/novis-lang/novis/commit/d57dd2bb55dd931193241da61542a92fc74270e7))
- **check**: a folder check keys each file it loads, and the reading commands' extension check has a test ([`9c4da149`](https://github.com/novis-lang/novis/commit/9c4da1498ad1afb2ef5433dd3b3ca66282d29f15))
- **check**: a one-file check of a plain test file sees the classes of its test folder ([`268abb14`](https://github.com/novis-lang/novis/commit/268abb14107c0c74e957a4b020e3611805071d40))
- **ci**: a Linux runner with no Ubuntu archive in apt's sources gets it before Chromium installs ([`137841f2`](https://github.com/novis-lang/novis/commit/137841f223b4415661e1bfb04cdb44db96bb348a))
- **ci**: the Windows wit-bindgen zip is unpacked with Expand-Archive ([`805a2260`](https://github.com/novis-lang/novis/commit/805a2260a5041111ea0e4b4c37e109de781e6c27))
- **ci**: the cost guards name their commit, so a test step no longer compiles nvs-cli again ([`2609b0ff`](https://github.com/novis-lang/novis/commit/2609b0ffd7037bd102d9a9264fddb8732b9ce795))
- **ci**: the macOS diagnostic step runs all three growth tests and names cold_memory's sites ([`62de98f8`](https://github.com/novis-lang/novis/commit/62de98f883cdf6147fc4d960b6a3a2b239b617e1))
- **cli**: a watched test run reads its heap between two passes of the change check ([`a243114d`](https://github.com/novis-lang/novis/commit/a243114dff8c2fdd628483491d682866d02e30fc))
- **cli**: nvs update-check deletes the usage folder version 0.0.6 kept ([`5d3ac96b`](https://github.com/novis-lang/novis/commit/5d3ac96b09f51acd9e15a6da7b3b32f1370f8285))
- **cli**: the build script reads the dirty marker without writing git's index ([`c6246313`](https://github.com/novis-lang/novis/commit/c6246313227954113ca92205774072328bc8364c))
- **close**: class-values-stay-home's rendered files, rustfmt and website stamps are current ([`b29652d6`](https://github.com/novis-lang/novis/commit/b29652d663d069fe4c4789ff6c95c79c8e6f4b4e))
- **code**: a refactoring writes each file whole or not at all, and never a fetched package's file ([`61381e2c`](https://github.com/novis-lang/novis/commit/61381e2c35cc1b1d8271dfb1d6d47c45e9a86168))
- **db**: a SQLite transaction a program opens keeps one pool thread to its end ([`7453b0dc`](https://github.com/novis-lang/novis/commit/7453b0dc39fe52507c4f82e156e6999dccec9e21))
- **db**: a private SQLite database stops growing at the request's headroom, and SQLite's memory bound is stated ([`617fe66b`](https://github.com/novis-lang/novis/commit/617fe66b978489a7a6a77ef2106d312088c133e7))
- **db**: a queryEach walk counts one statement, and statementCount has its capability row and a third case ([`8ff63080`](https://github.com/novis-lang/novis/commit/8ff63080bdb8740aa9daf28cfff4f7caa3264b0b))
- **deps**: every extension, fuzz and guide lockfile takes serde 1.0.230, since 1.0.229 was yanked ([`ca329969`](https://github.com/novis-lang/novis/commit/ca329969a1611c6d940beb855bf5cfd77a1e78d7))
- **deps**: owned_ttf_parser is 0.25.3 and ab_glyph 0.2.33, so no yanked crate is locked ([`fefd1470`](https://github.com/novis-lang/novis/commit/fefd14707b41cb0033fb22624fac14f75f298bb2))
- **deps**: serde is 1.0.230, since 1.0.229 was yanked ([`7616981d`](https://github.com/novis-lang/novis/commit/7616981df155a9fd48ae555e47bbcf632d9164ee))
- **derive**: the attributes chapter, its pages' questions and its perf match the derive-gaps texts ([`08496820`](https://github.com/novis-lang/novis/commit/08496820e1245efd7ddd0fc6ebcb34a5da02176b))
- **disk**: the sweep reads cargo's build/<pkg>/<hash> layout and deletes a dead unit whole ([`9cfdd47a`](https://github.com/novis-lang/novis/commit/9cfdd47ac293d4de8cb57ccd2d007a1b1cbf85f0))
- **examples**: the thisMethod examples are in the layout nvs fmt writes ([`86084c93`](https://github.com/novis-lang/novis/commit/86084c930e201e7eff8d35cd61692fc803daebc6))
- **graph**: a class value copied to another unit is that unit's own class of that name or an error ([`3b9c73f7`](https://github.com/novis-lang/novis/commit/3b9c73f7df77d9db914392076dee02743efb1aa8))
- **host**: a Ceph or AFS directory is named as one whose changes the timed check finds ([`a561943c`](https://github.com/novis-lang/novis/commit/a561943c3a93bb911e8c3ff8aebf5fe8e0e339f0))
- **host**: a drive whose poll parked polls again, so a keep-alive request after a streamed answer is read at once ([`faf882f2`](https://github.com/novis-lang/novis/commit/faf882f2fa73d97accada4d450e1d01bef7e6d48))
- **host**: a resting core frees the constant sets no loaded unit holds ([`879f3443`](https://github.com/novis-lang/novis/commit/879f3443378a9b65fd4c0a21c9d60bb33074d6ea))
- **host**: a stream dropped inside the reactor's turn leaves its registration to the close ([`2baaebc1`](https://github.com/novis-lang/novis/commit/2baaebc183fcdc8ff47f9e027a0b6f589b3afb89))
- **host**: a stream with both halves pending stays registered for both ([`7b001bc7`](https://github.com/novis-lang/novis/commit/7b001bc7002740d700da52b703566f0cba989446))
- **host**: a watchdog registration makes its publication lock when it is made ([`683af853`](https://github.com/novis-lang/novis/commit/683af853c56bf8433fc24cc2622fdd50e19f9844))
- **host**: an idle line that moves the clock by nothing waits for each core's next wait ([`e459bcad`](https://github.com/novis-lang/novis/commit/e459bcad95cb3ae42e659c89f093f46383e1eb5d))
- **ir**: a loop inside an inout foreach carries the array the outer loop writes ([`fdd975f2`](https://github.com/novis-lang/novis/commit/fdd975f26b08e0d10ac711c2acd7e2a2aa1959c4))
- **kex**: an ML-KEM-768 private key is overwritten with zeros when its exchange ends ([`11d656bc`](https://github.com/novis-lang/novis/commit/11d656bc3502ca275ab688fd446aeff5299fd79c))
- **lang**: a folder named `Core` that an autoload glob with no prefix matches is E0327 ([`996a4342`](https://github.com/novis-lang/novis/commit/996a43424306b65b4971fd81987b577f916b71e3))
- **lsp**: a burst of library changes parses and checks no more than the same changes one by one ([`a20f084c`](https://github.com/novis-lang/novis/commit/a20f084cb61cd40e104deb85758b78b2f549a78c))
- **lsp**: a compacted index keeps one copy of each name, so a built and a loaded index rest at the same bytes ([`9d20a59b`](https://github.com/novis-lang/novis/commit/9d20a59bd6f01b87fa31ff8e32f5322fc40e1311))
- **lsp**: a disk change is judged by the text its record was built from ([`efd9c6f6`](https://github.com/novis-lang/novis/commit/efd9c6f6cb2d88d7f7e0eb55020fdc5558c9fcaf))
- **lsp**: a disk change parses the changed file once, and a mark keeps a parse newer than the kept text ([`730e659f`](https://github.com/novis-lang/novis/commit/730e659fd6b4253fda1a33f3ae3f513027951309))
- **lsp**: a disk change the index compared reads its file once ([`2828498c`](https://github.com/novis-lang/novis/commit/2828498cd4a72a05ba5b9f5dcff5f253a698ff8c))
- **lsp**: a disk event is skipped only when every open reader loaded the text on disk ([`f5ba0ad6`](https://github.com/novis-lang/novis/commit/f5ba0ad638c588d1ed24b470062c0382ae57bfda))
- **lsp**: a folder whose contents changed starts no rescan of the folder ([`f5741504`](https://github.com/novis-lang/novis/commit/f57415045b2209d813cc9b09e9f0ff66859e044e))
- **lsp**: a parse cache gives a file's rows only for the text it loaded ([`08b317b2`](https://github.com/novis-lang/novis/commit/08b317b2c74e627f0190cd9a70e23aa16bb72c47))
- **lsp**: a plain file gathers its test folder's table only under the surveyed workspace ([`69279870`](https://github.com/novis-lang/novis/commit/692798701582b9ec4085ba5db94baa46de1e45e9))
- **lsp**: a plain test file sees the classes of its test folder in the editor and nvs code ([`9f42aacc`](https://github.com/novis-lang/novis/commit/9f42aaccc8fb7d17d20f0f571a518a4e61cb2bf6))
- **lsp**: a posted name's key moves to a record still posted when its first poster leaves ([`2f5a997f`](https://github.com/novis-lang/novis/commit/2f5a997f3075a5c3df6de15aff30812788c69560))
- **lsp**: a record shares the cache's rows of its file, so a disk change leaves the rest where it was ([`6db3e277`](https://github.com/novis-lang/novis/commit/6db3e2779ecb38d2d016b35fd042a800a76312e1))
- **lsp**: a record's looked-up names are the index's own copy, whichever thread built it ([`32105d9e`](https://github.com/novis-lang/novis/commit/32105d9efdbd4efa40524bbdf266f53758b7b755))
- **lsp**: a renamed folder, an .nvsx and an included settings file reach the index ([`da999930`](https://github.com/novis-lang/novis/commit/da999930e1fa1a1ddcb5cc9775874d68f08be460))
- **lsp**: a second watcher event over the same text starts no turn ([`e3adaf2a`](https://github.com/novis-lang/novis/commit/e3adaf2a6e27f48ca99372ab7017b70bbd62d509))
- **lsp**: a server at rest frees its empty backlog's room ([`fc94dae9`](https://github.com/novis-lang/novis/commit/fc94dae929c8b5154469bbaa69a2da3884528eac))
- **lsp**: a settle counts the files the survey parsed for it ([`bdbc513e`](https://github.com/novis-lang/novis/commit/bdbc513e6d44a430c5aaaebfdf9499cabfd8fa9f))
- **lsp**: a watch event for a file nobody wrote since the index read it queues no turn, and its record is deleted ([`65a294b0`](https://github.com/novis-lang/novis/commit/65a294b0cb679446520c923a45a758df7927db40))
- **lsp**: a watch that cannot be set is logged once and the disk is checked at the long idle ([`f155a1ad`](https://github.com/novis-lang/novis/commit/f155a1ada03062ac147f757e42d6eb08c10e6f8e))
- **lsp**: a watcher event after shutdown is skipped, and exit still ends the server ([`d1f2ef8a`](https://github.com/novis-lang/novis/commit/d1f2ef8ad5061b8c4257b5ad758d870a9574f63c))
- **lsp**: a watcher event over unchanged closed sources leaves every kept analysis current ([`2ed22b10`](https://github.com/novis-lang/novis/commit/2ed22b10cc1af8ca6cadde2cda2a3880af7af3f1))
- **lsp**: a worker result read across a write and a write back is sent again ([`373390e5`](https://github.com/novis-lang/novis/commit/373390e53932d857338fcd9c4f064f77e71252aa))
- **lsp**: a worker result whose taken rows differ from a waiting reach is sent again ([`6ecc115d`](https://github.com/novis-lang/novis/commit/6ecc115d21ac901a1fdab1b5c3131e5395c7c5b1))
- **lsp**: a worker's text read after a file's mark is filed and takes the mark back ([`e990155c`](https://github.com/novis-lang/novis/commit/e990155cb30a00fcc086c80e4d3ea1c4b1278e27))
- **lsp**: an edited lent file's turn files its records under its lender, so the index does not depend on edit history ([`4ae61b79`](https://github.com/novis-lang/novis/commit/4ae61b79d7c311960ca93fac905f751600b3fa46))
- **lsp**: an extend block's members are surface rows, so a caller of an added method is checked again ([`3dea725d`](https://github.com/novis-lang/novis/commit/3dea725dd79e6770d0db057e2d0879772bdbe608))
- **lsp**: an index count reserves only what the file holds, and a deleted file leaves no mark ([`d3d05a11`](https://github.com/novis-lang/novis/commit/d3d05a11d406e787abda08c2d41df8d4d303b333))
- **lsp**: every record keeps the one copy of a name the index posts ([`e68608d7`](https://github.com/novis-lang/novis/commit/e68608d7ff6e9475689cd4b15f6104b1fe519b51))
- **lsp**: every walk over one parse cache shares one copy of each declared name ([`261ab356`](https://github.com/novis-lang/novis/commit/261ab35600025a596afa2b236fe48cf6b731fbd4))
- **lsp**: the front caps a message, ends a child that runs on, and survives a failed start or a replaced binary ([`77646e59`](https://github.com/novis-lang/novis/commit/77646e595bacd50d429d399757f9b84df83564f4))
- **lsp**: the long idle frees every list a parse, a check and a lowering keep on the server's thread ([`05e85f44`](https://github.com/novis-lang/novis/commit/05e85f441c1e624210b6ef3da1505dea1fd3be4c))
- **lsp**: the long idle frees the last watcher event's source texts ([`a46cdf41`](https://github.com/novis-lang/novis/commit/a46cdf413f64f2c01cb008b1ceec7baad172278c))
- **lsp**: the server frees the last check's lists when it rests ([`0a4e7948`](https://github.com/novis-lang/novis/commit/0a4e7948d56fadcd568bd3ef3fb6cd8b6a7de978))
- **mail**: a core past the account's connection count keeps no session ([`38cbb031`](https://github.com/novis-lang/novis/commit/38cbb031714a04f2298e68b923a5ab738a6605f6))
- **mail**: a reply line and an address carry no control character ([`4a17523e`](https://github.com/novis-lang/novis/commit/4a17523e5fed2b4684fe48d34f236760439365f8))
- **mail**: only a throttle reply pauses the account ([`2221be6a`](https://github.com/novis-lang/novis/commit/2221be6a91ea71be75e25a726e098290f8633373))
- **names**: the extensions' formatters, readers and SVG makers are reads rows ([`3852c84d`](https://github.com/novis-lang/novis/commit/3852c84d2a2eb9c3b55e6deb91e6c5ab05f51ed5))
- **nv**: a WSL copy that lost an object of its own is synced with the whole tree ([`c45ec5d4`](https://github.com/novis-lang/novis/commit/c45ec5d43848130443b87a4597bbb9f82d22c1d6))
- **nv**: a question stamp given a URL Git Bash turned into a path says how to run it ([`1332c350`](https://github.com/novis-lang/novis/commit/1332c350b61adb494742689dfa7a5f6348e28338))
- **nv**: start-cost's profile runs nvs with a store, as the tests do ([`e21ab1b9`](https://github.com/novis-lang/novis/commit/e21ab1b97cf2929535eb0fd8ffba5a3eefa91be7))
- **queue**: a SQLite push's transaction runs as one blocking job ([`366a5310`](https://github.com/novis-lang/novis/commit/366a53107851f4b3f9f05e5972e89bf8d84410c3))
- **queue**: a class value anywhere in a job's arguments is an error, written by a toJson too ([`9c37dabd`](https://github.com/novis-lang/novis/commit/9c37dabd3ab4195ac0d72ad83252fd284ec31cdf))
- **queue**: a job's arguments are read back at the depth push encodes them ([`5d57a1ad`](https://github.com/novis-lang/novis/commit/5d57a1ad8ad0d3854f03b17236c713e16f8efa11))
- **queue**: a job's stored error has no control character, and a hint is held to a day ([`2e0984a2`](https://github.com/novis-lang/novis/commit/2e0984a2a6c5025e107c8baa33b2baf8b950bc52))
- **queue**: a keyed push that loses the race to another push of its key returns the pending job ([`ad84b625`](https://github.com/novis-lang/novis/commit/ad84b625a690d6368d9f40f7538c34cbf5651264))
- **reflect**: the goal's code is rustfmt-clean and its six reference pages carry current questions ([`a97d56d5`](https://github.com/novis-lang/novis/commit/a97d56d5934407f1bc10065849e2d74799b75054))
- **registry**: nvs registry key writes its key file whole in a private folder ([`b75f2070`](https://github.com/novis-lang/novis/commit/b75f2070c6309126a28f5a30b5b75f6e6b84e0ae))
- **runtime**: a blocks build takes no backtrace on a thread that panics ([`739bc73a`](https://github.com/novis-lang/novis/commit/739bc73ac7f2c6ea95cc03ba06aead312143f42e))
- **runtime**: a blocks site starts past the allocator's entry on macOS too ([`608f01f9`](https://github.com/novis-lang/novis/commit/608f01f9f91cb36b4da081fd2a54eb97f9eb9cdc))
- **runtime**: a blocks site starts past the first allocator entry and names its thread ([`e75a3d4a`](https://github.com/novis-lang/novis/commit/e75a3d4a314a7003528fa503e1ad2d7f2ae0120c))
- **runtime**: a footprint log's writes move none of a debug process's heap counts ([`ee182271`](https://github.com/novis-lang/novis/commit/ee182271143a4ebed8cbd90a9ee358def74fd623))
- **runtime**: a request near its ceiling arms its next collection half the room above its live data ([`e126afc8`](https://github.com/novis-lang/novis/commit/e126afc8448bc782731c7589d0c8fb6b4148d465))
- **runtime**: a search answers what a scan answers, and a write-heavy array stops building its index ([`96a4e21e`](https://github.com/novis-lang/novis/commit/96a4e21e3b0fa3a9bdfd973634cd5cc4176f9275))
- **runtime**: a task, a later slot and after-response work call through the request's call table ([`8e1d9736`](https://github.com/novis-lang/novis/commit/8e1d9736344294a49418ba5e5df24a5e23ec3e5a))
- **runtime**: a thread's exit skips the registry unlink while Windows ends the process ([`4e37320f`](https://github.com/novis-lang/novis/commit/4e37320f05bb677e5d936a9a0c654071dce4173b))
- **runtime**: after-response output in the log is cut at 64 KiB per record, with its whole length ([`70215b6f`](https://github.com/novis-lang/novis/commit/70215b6f006485b573ba3384e82c314cbab0d8d1))
- **runtime**: every catchable error names a wrong value by its kind word ([`386c3578`](https://github.com/novis-lang/novis/commit/386c3578dd2862c1597ea04b8ff1fbfe29976a75))
- **runtime**: no writer ever treats a constant array as unshared ([`d9a39e40`](https://github.com/novis-lang/novis/commit/d9a39e408dbb56c5e0866d9ca7a85a472b2a8aaa))
- **runtime**: the crash handler's install joins its two conditions in one let-chain ([`e17d1c28`](https://github.com/novis-lang/novis/commit/e17d1c282c8f7197153bbca3956448785f88fa03))
- **runtime**: the footprint log's kept lines stay out of the process's live heap ([`e84dec09`](https://github.com/novis-lang/novis/commit/e84dec096702c77f48fb30131012b12510640b96))
- …and 39 more, in the full changes below.

#### Performance

- **bench**: seven attribute benches are measured again after their chapter changed ([`6bf13779`](https://github.com/novis-lang/novis/commit/6bf13779c7d3604cb23ab0ebf4c8ccd14a09e946))
- **check**: a resolved call shares its method's parameter lists ([`9692fc74`](https://github.com/novis-lang/novis/commit/9692fc741205c6be60b6b51eaa0c0b2a492ea197))
- **check**: a warm nvs check takes its copy and form warnings from the store and lowers no file ([`9d94fe22`](https://github.com/novis-lang/novis/commit/9d94fe2297c9a2005db78bda87df79098082ba74))
- **check**: a whole-program check lowers its warnings one file at a time ([`f5f66c3d`](https://github.com/novis-lang/novis/commit/f5f66c3def478c781bed2f538e8354b420b5e66a))
- **check**: the program's expression table frees its spare room after the walk ([`11d1e982`](https://github.com/novis-lang/novis/commit/11d1e982a549260ed4d0f3e58529fb4b059f4287))
- **cli**: a check's front-end key hashes the extensions' text as it is written ([`5e884683`](https://github.com/novis-lang/novis/commit/5e88468386072a3569de1c6e7785c1ce5a4cc36d))
- **cli**: a one-shot check with no store keeps no copy of a walked output ([`20f061e2`](https://github.com/novis-lang/novis/commit/20f061e20c8a011b3824ea3c948fa7222f8c6a9a))
- **cli**: a one-shot check writes each file's record as its walk ends, so one record is live at a time ([`091c941e`](https://github.com/novis-lang/novis/commit/091c941e6d17b06280cd4023174b473edb046b41))
- **cli**: a one-shot check writes each kept record as it is encoded, so no record is held twice ([`9c188257`](https://github.com/novis-lang/novis/commit/9c1882572d0ffbd6f9d528759c834e64457ce4fa))
- **cli**: a record's path in the store is built in one allocation ([`3e6dfdb9`](https://github.com/novis-lang/novis/commit/3e6dfdb9f7cbee6e4f5e79fe9c13f7be4a259487))
- **cli**: a store's temp file path is one allocation ([`8d2307cf`](https://github.com/novis-lang/novis/commit/8d2307cfabc6d8378b36d4c94a13d2ffa4ab1079))
- **cli**: nvs test, check <folder>, build, meta, doc and config check read the store's records ([`dbcaf5a6`](https://github.com/novis-lang/novis/commit/dbcaf5a68d2cbe3a527006f21f5af55ec3d3c004))
- **code**: a warm nvs code outline, show and refs read no source file but the one asked about ([`f819dfd7`](https://github.com/novis-lang/novis/commit/f819dfd77ce9b6a8b8b13ad82f962231964fe064))
- **code**: the index file keeps the autoload survey, so nvs code after a body edit walks no program ([`df53df9d`](https://github.com/novis-lang/novis/commit/df53df9d4d66c3fa24aaf5818799068f7764b2a2))
- **db**: every Core\Db class is measured again after its cards changed, and executeMany's page fits its bound ([`6fcc8cef`](https://github.com/novis-lang/novis/commit/6fcc8cefcccc0842f2d14d195c690711a623b0c6))
- **db**: every member the goal moved is measured again, and Row::instant's bench reads a zone-less column ([`d404ef47`](https://github.com/novis-lang/novis/commit/d404ef47fbcfa3c925602f321e6f7892b6eb39fd))
- **diagnostics**: a source file's line index is one exact allocation ([`c7a1d965`](https://github.com/novis-lang/novis/commit/c7a1d965c4435b401702ffb655a6a6a39baa458c))
- **front-end**: an expression entry, an expression and a statement box their rare wide parts ([`788fd452`](https://github.com/novis-lang/novis/commit/788fd4524c5fc4d47908f5947960566272cf162d))
- **hir**: a Core roster lookup builds no name ([`201d745a`](https://github.com/novis-lang/novis/commit/201d745aa1d7e77a53280d8f82186d8c3e196c5a))
- **hir**: a QName is one shared string, so a clone allocates nothing and printing one builds no string ([`011b9f5c`](https://github.com/novis-lang/novis/commit/011b9f5c90667f93b7bc774f2d173234c1eeb70a))
- **hir**: a class with no nested enum, alias or attribute builds no owner name ([`cc407bdd`](https://github.com/novis-lang/novis/commit/cc407bdd77a56ab9bda44d5d38adfe7c0be71105))
- **hir**: a class's member names sit in one string per kind ([`673a5e88`](https://github.com/novis-lang/novis/commit/673a5e886e8b2e67858394b0ca0bea365bc0a1dd))
- **hir**: a file's hierarchy pass compares a name with `Revocable` by its text and builds none ([`7c9a79c6`](https://github.com/novis-lang/novis/commit/7c9a79c62255c4954855523f2cf95ff64bba255e))
- **hir**: a file's recorded names are shared, never copied ([`c7c63a6b`](https://github.com/novis-lang/novis/commit/c7c63a6b75a8f42b50be5ae9e5d6b4fd4b436857))
- **hir**: a namespace line is split once per file, and the member check reads the resolver's use maps ([`9e6d4ffc`](https://github.com/novis-lang/novis/commit/9e6d4ffca99019b7a47cbd9d8703134f91a84c2a))
- **hir**: a pass that walks a declaration shares its declared name from the symbol table ([`76738ec6`](https://github.com/novis-lang/novis/commit/76738ec6e3779c3f4755e6cd4f569a54c938ddc9))
- **hir**: a reference to a declared class shares the declaration's name ([`fe5f5f57`](https://github.com/novis-lang/novis/commit/fe5f5f573dacd8e89bf703a220a6f82f9cf1a8e5))
- **hir**: a use line's target shares its declared name ([`35f6f1b7`](https://github.com/novis-lang/novis/commit/35f6f1b7d8513a99f2da99a58954efdc8daf19b2))
- **hir**: a used or missed class shares its name's text, and a member's symbol is one exact allocation ([`def4eb28`](https://github.com/novis-lang/novis/commit/def4eb287808aa55f3533f643957dcc1d08ec128))
- **hir**: a written namespace splits into its segments with no name built first ([`83931861`](https://github.com/novis-lang/novis/commit/83931861fc2f4f437929c422135cf9d6fcaf8fba))
- **hir**: an autoload probe builds its path in one allocation, and a recorded probe moves its paths into the trace ([`8959c7a2`](https://github.com/novis-lang/novis/commit/8959c7a255db93185bd9b2742ce5fd32035db760))
- **hir**: an autoloaded file's path is compared with its class name in place ([`6641ee12`](https://github.com/novis-lang/novis/commit/6641ee1280f43cac324a64b8a86ccfbe5d43d75e))
- **hir**: an autoloaded file's shape scan keeps its namespace as the text its line writes ([`2d97f534`](https://github.com/novis-lang/novis/commit/2d97f534805344571d5ed1d6fb06104e89fbca0a))
- **hir**: an import's short name is a slice of its target, so a use line keeps no second copy ([`162f2494`](https://github.com/novis-lang/novis/commit/162f24945fbd10786fcba0a2588169c4807cad1f))
- **hir**: each pass reads a namespace line's segments from the file's use maps ([`a2041ed8`](https://github.com/novis-lang/novis/commit/a2041ed8ecb5f5525885acc23c61fc9c122e4278))
- **hir**: the hierarchy, member, alias and constant passes read each file's use maps ([`271c895c`](https://github.com/novis-lang/novis/commit/271c895c17cc9ecfcf3c9a9fb0aef38e2195413b))
- **hir**: the name resolver's hot paths build no name they then throw away ([`d0ab3053`](https://github.com/novis-lang/novis/commit/d0ab305343cab9079f163dbeeda850ad7b572d2a))
- **hir**: the project walk lists every folder into one list ([`786285c7`](https://github.com/novis-lang/novis/commit/786285c740c2ceec889e4b3a6ee668c3f75434cd))
- **hir**: the project walk lists folders with read_dir and reads ignore files itself ([`e8e3f156`](https://github.com/novis-lang/novis/commit/e8e3f156d3a37c6ed8c17e9f54464033108d8e02))
- **hir**: the require walk and the constant pass read the resolver's use maps ([`d3cb3f79`](https://github.com/novis-lang/novis/commit/d3cb3f798af69939c92f956646b946aaec32e2b4))
- **hir**: the require walk builds an undeclared class's name once and shares it ([`6b974777`](https://github.com/novis-lang/novis/commit/6b9747773f404630ac5d1e67a6f3faf7e70699a8))
- **hir**: the require walk builds no name for a Core class ([`9726b775`](https://github.com/novis-lang/novis/commit/9726b775db6585f20a61e11e51e71aae61152295))
- **hir**: the require walk shares a declared class's name ([`1ad2beb2`](https://github.com/novis-lang/novis/commit/1ad2beb259155822ae5dadf6df9d60835d1ecd0d))
- **ir**: a Core name is read as the QName's own text, and a frame's exit sorts only its refcounted locals ([`0f7d5521`](https://github.com/novis-lang/novis/commit/0f7d5521e977e653332643cf8037e5dbe2d2d684))
- **ir**: a block builds its instructions in a list an earlier block gave back ([`98a268b2`](https://github.com/novis-lang/novis/commit/98a268b227f187529961b18c61bb8dcd27aa64b0))
- **ir**: a branch's environment reuses a map a join freed ([`b82246b3`](https://github.com/novis-lang/novis/commit/b82246b3fbc829eda2bc9996d9c63ec07279fb7d))
- **ir**: a call instruction shares its resolved call's label ([`3842a1ad`](https://github.com/novis-lang/novis/commit/3842a1ad8d067e6f534614513914eecd45a98553))
- **ir**: a call's arguments are kept inline up to seven ([`fd0f9643`](https://github.com/novis-lang/novis/commit/fd0f96436024e90dff046e1b2961a1a6444e3911))
- **ir**: a call's arguments in parameter order lower into one list, and its slots are shared ([`2de92f48`](https://github.com/novis-lang/novis/commit/2de92f48d74312d35e370f977e8f2699d2f7a566))
- **ir**: a call's temporaries are released and forgotten in place, with no list ([`70be423f`](https://github.com/novis-lang/novis/commit/70be423fa765c62a42118be4eb4e6f6b0f5beecf))
- **ir**: a class descriptor constant and a `new` share the resolved class name ([`7d67b490`](https://github.com/novis-lang/novis/commit/7d67b49073a44e80cdf14746da69ec9057610f35))
- **ir**: a class property read borrows its name from the checker's record ([`40ae7804`](https://github.com/novis-lang/novis/commit/40ae7804963279fc0f9424f01eba2e46012438d3))
- **ir**: a constructor's promoted stores share one class name and borrow the field's ([`dac8bd27`](https://github.com/novis-lang/novis/commit/dac8bd2773dba573fa0638baba33a83bce4e4f91))
- **ir**: a field or static-property instruction shares the resolved class name ([`5468138b`](https://github.com/novis-lang/novis/commit/5468138b5ca60c6c64f772f1e8bae3b2f3a16e84))
- **ir**: a frame label and a raise site share their function's label and file ([`ae3bdd8c`](https://github.com/novis-lang/novis/commit/ae3bdd8cbfc037d1fd0f7a34e690ca7e1afd58d7))
- **ir**: a freed file part's function lists serve the next file's lowering ([`f1b8cf4c`](https://github.com/novis-lang/novis/commit/f1b8cf4ceb07bcd6d461b2b5dbb47f670c4d9b6f))
- **ir**: a freed function's parameter type list serves the next method's lowering ([`c66c8acd`](https://github.com/novis-lang/novis/commit/c66c8acdf8d1e8cb54d7055a545e3aec54c9a9fa))
- **ir**: a function records its statement and edge spans in lists an earlier one gave back ([`3b47be5c`](https://github.com/novis-lang/novis/commit/3b47be5ca26693afe7fbb48cdebad2b35df78c69))
- **ir**: a function the check's passes free gives its lists to the next one ([`920cb5d2`](https://github.com/novis-lang/novis/commit/920cb5d2264026f260c5974256203f4e12159c01))
- **ir**: a function's backtrace frame text is built at its exact length ([`bdc208a0`](https://github.com/novis-lang/novis/commit/bdc208a0b1a943abfbf84ffa6316f7c485a01590))
- **ir**: a function's block list is one an earlier function gave back ([`a89bb4f0`](https://github.com/novis-lang/novis/commit/a89bb4f081dfe4c965641ea8f0e65153bd051c16))
- **ir**: a function's blocks grow one list, and a method binds its parameters with no copy of a name ([`154dc2a6`](https://github.com/novis-lang/novis/commit/154dc2a68379efd347390d4daea4e8b689651296))
- **ir**: a function's effect parts build its type and definition maps only for a callable it runs ([`790e137c`](https://github.com/novis-lang/novis/commit/790e137c6591e177ed9e57c35b4a1afb6471f881))
- **ir**: a function's effect parts keep their callee names in one exact string ([`db902c62`](https://github.com/novis-lang/novis/commit/db902c62b9aeaea67845bc49f0b0c7db99fef66b))
- **ir**: a function's frame label and member are one shared string ([`c3a42def`](https://github.com/novis-lang/novis/commit/c3a42def293357c840df77ebc17a23e9dcbe7711))
- **ir**: a function's frame label is built in one allocation ([`cc5559ff`](https://github.com/novis-lang/novis/commit/cc5559ff50a4e766e099c9c5e828f46abccebb86))
- **ir**: a function's lowering forks branch environments into maps earlier functions freed ([`61960f4e`](https://github.com/novis-lang/novis/commit/61960f4ec75d0c2a4651840de5600b3fbcdbfaaf))
- **ir**: a generator's and an anonymous function's label is one allocation ([`506b5acb`](https://github.com/novis-lang/novis/commit/506b5acb360b794468b31a3d51f96db04fd19534))
- **ir**: a join edits an owned incoming environment in place ([`7f118ba0`](https://github.com/novis-lang/novis/commit/7f118ba0fc9d19f146334a2910aaee9aff1c5fb4))
- **ir**: a join takes its incoming environments, so a one-edge join and a short circuit copy none ([`e6362ad4`](https://github.com/novis-lang/novis/commit/e6362ad4bea50bdb3a04a22d61e01f5b02377bf8))
- **ir**: a landing block takes its room once with its locals, and a read's root borrows its name ([`c3dc221a`](https://github.com/novis-lang/novis/commit/c3dc221afafb66f84219a942a6d2335221226f1a))
- **ir**: a landing block takes the room for its releases once ([`7029e290`](https://github.com/novis-lang/novis/commit/7029e2905b5f3e926dbdb506d4d3e8759e3f05d4))
- **ir**: a landing block's backtrace label is built once per line and shared ([`82a31435`](https://github.com/novis-lang/novis/commit/82a3143539f608dbbbbf1775b4940870a29b536b))
- **ir**: a landing block's backtrace label shares its function's part and keeps its line apart ([`844473d9`](https://github.com/novis-lang/novis/commit/844473d97964e941649ac45f08f552327924374d))
- **ir**: a local bound again shares the name an earlier bind made ([`903069a2`](https://github.com/novis-lang/novis/commit/903069a261b4cc1a9b60c10bd132bdfc32852b99))
- **ir**: a loop's scan and a join copy no name they already have ([`10ed0778`](https://github.com/novis-lang/novis/commit/10ed077827c9372b2edd991014dbe4759dfd5590))
- **ir**: a lowered function's blocks share one list of its instructions ([`20830565`](https://github.com/novis-lang/novis/commit/20830565448b71194ad4dc5f46ef63a2eebae1a9))
- **ir**: a lowered function's name is its frame label's shared string ([`59d98f94`](https://github.com/novis-lang/novis/commit/59d98f948f8e3a0a927ae3a7901b417f3727d04d))
- **ir**: a lowering environment keys its locals by a shared name, so a clone copies no string ([`d2983c46`](https://github.com/novis-lang/novis/commit/d2983c462af1847561cc93876d1f92436a6f9d69))
- **ir**: a method call on its resolved class shares the call's label ([`face2124`](https://github.com/novis-lang/novis/commit/face21243b141eea1fbaaa9a1fb948efff63200e))
- **ir**: a method call's label and a class's method list build no growing string ([`93bc89c5`](https://github.com/novis-lang/novis/commit/93bc89c57c02580d349971c489a36fc7183f821c))
- **ir**: a method's entry environment and its release order reuse freed room ([`8ed9a001`](https://github.com/novis-lang/novis/commit/8ed9a001080dbae2fa21ff738c0d798bbdbfdb10))
- **ir**: a method's parameter check builds its label only for a test it emits ([`0a4762af`](https://github.com/novis-lang/novis/commit/0a4762afaceedb8874aa7a7c2a7826cc4a987ce2))
- **ir**: a property read copies its name once, and an effect slot shares its class ([`f7157707`](https://github.com/novis-lang/novis/commit/f7157707d37dfab210cf0b89e524e5b1d92342bd))
- **ir**: a property's name is the signature's shared string from the check to the effect summaries ([`e2a261c6`](https://github.com/novis-lang/novis/commit/e2a261c625427f066723749a3f341bc577297451))
- **ir**: a raise site shares its function's file and member, and an instruction is 144 bytes ([`0b73c73b`](https://github.com/novis-lang/novis/commit/0b73c73be143b8906a20a1c92427864fa01e8abe))
- **ir**: a revocation check reads the call's class name with no copy ([`7b014bff`](https://github.com/novis-lang/novis/commit/7b014bff7bb19f62488431d2b81dab30ed7f5195))
- **ir**: a slot or parameter check shares the checker's resolved class name ([`8553e540`](https://github.com/novis-lang/novis/commit/8553e5405327979c505a3fe985072632999402e4))
- **ir**: a static call keeps its named class as a shared name ([`f073fdbd`](https://github.com/novis-lang/novis/commit/f073fdbda07637cf3858fc5dbaac4e5294f5488b))
- **ir**: a terminator's targets, a merge's edges and a function's type map allocate once or not at all ([`cce02526`](https://github.com/novis-lang/novis/commit/cce02526cca93c9b383cc8000863602e637b1a88))
- **ir**: a try region's landing edges share one environment while nothing rebinds between them ([`9ba47c08`](https://github.com/novis-lang/novis/commit/9ba47c08c9fa0f678171c040dc4d564b5e41a103))
- **ir**: an anonymous function's literal is shared, not copied, when the lowering keeps it ([`9d8ea839`](https://github.com/novis-lang/novis/commit/9d8ea83997e0ca8377fa128db711bd05c1bb1da8))
- **ir**: an effect join takes its new slots' room once, and copies a whole set into an empty one ([`42d9fc68`](https://github.com/novis-lang/novis/commit/42d9fc6880cf93a437dd4213cf6f3ba0553c10f8))
- **ir**: an effect summary's slots share their names, and a lookup builds none ([`0ce1d101`](https://github.com/novis-lang/novis/commit/0ce1d101b2b218958fbbe54e637eeaa9baa44eca))
- **ir**: an enumeration of the program's classes writes each row into its array as it is built ([`b5972d14`](https://github.com/novis-lang/novis/commit/b5972d144b5731d1e7c4c91e6335848b91eb404c))
- **ir**: an operand is judged against the written arguments and holes after it, with no list per call ([`7e233b74`](https://github.com/novis-lang/novis/commit/7e233b7403da44a1346e3eaa528e7f168e4146fe))
- **ir**: ending a loop iteration copies none of its frame's sets ([`1624237a`](https://github.com/novis-lang/novis/commit/1624237af3043f50778a0a341ac08dca5169b1fb))
- **ir**: every call's argument list is built as an Args ([`79466c52`](https://github.com/novis-lang/novis/commit/79466c521735f4ef4d884e0577b44898f26701b4))
- **ir**: every environment copy in the lowering reuses a freed map ([`94d3bcd4`](https://github.com/novis-lang/novis/commit/94d3bcd41c90c83a9aafba27b2827c4c845a6f44))
- **ir**: the effect summaries are keyed on each function's own name, so a solve copies none ([`acbe730a`](https://github.com/novis-lang/novis/commit/acbe730aac7c8fef4022e63948a7563dc14ce4e5))
- …and 185 more, in the full changes below.

#### Formatter

- **fmt**: four hir and types files read as rustfmt writes them ([`0ab5f70e`](https://github.com/novis-lang/novis/commit/0ab5f70e3cbe08f96d06bc51e7021e79b9b92bed))
- **fmt**: main.rs and the walk table test are formatted by rustfmt ([`6f322cb8`](https://github.com/novis-lang/novis/commit/6f322cb87d5ba47e4fb347ad73433055c04c39e9))
- **fmt**: nvs fmt formats files on every core and reports them in path order ([`c7f11ec4`](https://github.com/novis-lang/novis/commit/c7f11ec4d30970516faf29ec4d786c01d81bc380))
- **fmt**: the goal's new examples and attacks are in the formatter's layout ([`9c3a5bec`](https://github.com/novis-lang/novis/commit/9c3a5bec4af22318c8815c412aab22d7b738044f))
- **fmt**: the index's reach check and the growth verdict are rustfmt's shape ([`deb49be2`](https://github.com/novis-lang/novis/commit/deb49be2547ca9c41e7edfabc7557777a757a2dc))
- **fmt**: the lean-front-end slices' files are rustfmt clean ([`1cbb786e`](https://github.com/novis-lang/novis/commit/1cbb786eab04e87a70b9e20802d32d7d69f67d4e))
- **fmt**: the load view, the route crossing and the site rows are formatted by rustfmt ([`fe7b2f2f`](https://github.com/novis-lang/novis/commit/fe7b2f2f762333a3b0691ec0092dda6c17bea543))
- **fmt**: the lowering, hierarchy and conformance files stage 9 changed are rustfmt-clean ([`033e4ce1`](https://github.com/novis-lang/novis/commit/033e4ce19c63ba7976c5247a362112c25633ab96))
- **fmt**: the lowering, the call checks and the type table are rustfmt clean ([`413775eb`](https://github.com/novis-lang/novis/commit/413775eba1f5705a62d94d0dfc69a2e40738418d))
- **fmt**: the lowering, the ownership pass and two type-check files pass rustfmt ([`656ec0f9`](https://github.com/novis-lang/novis/commit/656ec0f9913bd488de084c9181d1c552d1381323))
- **fmt**: the mail, queue and update-check sources, a foreach attack and three rule chapters match their formatters ([`288a78fe`](https://github.com/novis-lang/novis/commit/288a78feb0bca34bf4924337cc6d4c18c1327403))
- **fmt**: the member table's name sets are formatted by rustfmt ([`4dfab9db`](https://github.com/novis-lang/novis/commit/4dfab9db7c557da247a43d3c0f779f46d8007697))
- **fmt**: the queue, JSON and HTTP transport sources and their tests are rustfmt-clean ([`6e215ea1`](https://github.com/novis-lang/novis/commit/6e215ea12e1c251b7ed0a880a9916cbcd7d918ea))

[Full changes](https://github.com/novis-lang/novis/compare/v0.0.7...v0.0.8) — 1017 commits.

## [0.0.7] - 2026-12-08

### Breaking changes

- The command `nvs telemetry` is removed. Novis does not count the commands you run, and it sends no usage data. Nothing replaces it. Delete any `nvs telemetry` line from your scripts, and the variables `NVS_TELEMETRY_URL` and `DO_NOT_TRACK` if you set them for Novis.
- `nvs update-check` prints the version you run and the latest version, and nothing about usage data. Its `--json` document has `"schema":2` and the fields `local`, `latest`, `update_available` and `error`. A script reads `update_available` and `error`. The fields `telemetry`, `telemetry_url`, `upload`, `last_upload`, `next_upload`, `uploads` and `bytes_sent` are removed.
- The option of `Core\Queue::push` that sets how many times a job may run is now `maximumAttempts`. `Core\Queue\JobStatus::maximumAttempts` returns the same number. Write `{ maximumAttempts: 3 }` where you wrote `{ maxAttempts: 3 }`.
- The enum of job states is now `Core\Queue\State`. Both `Core\Queue` and `Core\Queue\JobStatus` use it, so it is declared in the `Core\Queue` namespace. Write `Core\Queue\State::Pending` where you wrote `Core\Queue::State::Pending`.
- `Core\Queue::status` returns a `Core\Queue\JobStatus`. It has the state, the tries used and allowed, the time of the next run and the last error. Write `Core\Queue::status($id)->state()` where you wrote `Core\Queue::status($id)`.
- The `caseInsensitive` option of `Core\Str::compare`, `indexOf`, `lastIndexOf`, `replace` and `replaceAll` is replaced by `ignoreCase` and `ignoreCaseByLetter`. `ignoreCase: true` compares the text as `Core\Str::fold` changes it, so `"ß"` matches `"SS"`. `ignoreCaseByLetter: true` compares each letter in lower case, so `"ß"` does not match `"SS"`. Write `{ ignoreCase: true }` where you wrote `{ caseInsensitive: true }`. Write `{ ignoreCaseByLetter: true }` when `"ß"` and `"SS"` must stay different.
- A `class<T>` value in a `mixed` variable is a class and never equal to a string, and `Core\Reflect::typeOf` returns the new case `Class` for it. JSON and logs write the class name. `Core\Cache`, the session, `Core\Queue` and a database parameter throw a `LogicError` for a class value. Add a `Class` arm to a `match` over every `Core\Reflect::TypeKind` case. Convert a class value with `as string` before you store it.
- `autoload` is now a call, as in `autoload('./src', { prefix: 'App', code: true });`. The second argument lists the features the line adds to the folder, such as `routes` or `discoverable`, and two lines for one folder add up. So a module can use the classes of another module without serving its routes. Write `autoload('./src', { prefix: 'App', code: true });`, not `autoload 'App' from './src';`. Add the features each folder needs.
- A link to a route needs `links: true` on the `autoload` line of the route's folder. This is also true for a route of the same program. If the folder has `links` and no `routes`, the link goes to the module that serves the route. Add `links: true` to the `autoload` line of each folder whose routes you link to.
- `Core\Html::attributes` writes the attributes of an HTML tag. It no longer writes a space before the first attribute, so you write the space after the tag name, as in `<a <?= Core\Html::attributes($attrs) ?>>`. With this space, a code editor colors the tag name and the attributes correctly. Put one space after the tag name: write `<a {$attrs}>`, not `<a{$attrs}>`.

### New

- Every TLS connection that Novis opens or accepts offers the key exchange `X25519MLKEM768` first. It combines X25519 with ML-KEM-768, which a quantum computer cannot break, so an attacker must break both. A server that does not support it uses X25519, and the connection is not slower.
- An `sftp` connection offers the key exchange `mlkem768x25519-sha256` first. It combines X25519 with ML-KEM-768, which a quantum computer cannot break, so an attacker must break both. A server that does not support it uses `curve25519-sha256`.
- `nvs registry key` makes a key that signs with two algorithms: Ed25519, and ML-DSA-65, which a quantum computer cannot break. A note signed with this key is valid only when both signatures are correct. A registry key with only an Ed25519 key also works.
- `nvs lsp` starts a second `nvs` process that does the checking. If the checking process crashes, the server starts a new one with your open files, and the editor keeps working. After 10 minutes without work, the server replaces the checking process, and the system gets all of the old process's memory back.
- `Core\Mail::send` throws a `Core\Mail\SendError` when the mail server does not accept the message. Its `kind` is `TryLater`, `Rejected` or `Unknown`, and says if the same send can work later. After a `451` reply, the kind is `TryLater` and `retryAfter` is five minutes.
- `Core\Mail::send` throws a `Core\Mail\SendError` for every failure of the mail server. `SendError` is an `IOError`, so `catch (IOError $e)` still catches it. Mistakes in the call still throw a `RuntimeError`.
- A new `[mail.<name>.limits]` table in `nvs.toml` sets the limits of a mail account, such as `messages_per_minute = 30` or `recipients_per_day = 10000`. When a limit is full, `send` waits a few seconds or throws a `TryLater` error. After a `421` or `451` reply, every send of the account stops for five minutes and then starts again at half the rate.
- An account of a `[mail.<name>]` block keeps at most 4 open connections in each server process, across all cores. `connections` in `[mail.<name>.limits]` changes this number. The `max` of `[mail.<name>.pool]` still limits the connections of each core.
- A queued job can throw `Core\Queue\TryLater` to run again later, such as `throw new Core\Queue\TryLater('the shop API is busy', {after: Core\Time\Duration::minutes(10)})`. A job can throw `Core\Queue\GiveUp` to move to the dead-letter table at once. A job that throws a `Core\Mail\SendError` of kind `TryLater` waits at least its `retryAfter`, and the wait doubles up to one hour.
- `Core\Queue\JobStatus` is the result of `Core\Queue::status`. `nextRunAt()` is the time of the next run while the job waits, and `failedAt()` is the time the job moved to the dead-letter table. `lastError()` is the error of the last try, or `null`.
- `Core\Queue\AttemptError` is the error of one try of a queued job. It has the class of the error, its message, the time the try started and the wait the error asked for. The message is `tainted`, because a server can write part of it.
- `Core\Test::answerMail` makes the next `Core\Mail::send` in a test fail with a reply from the mail server. `answerMail('451 4.7.1 Try again later')` makes `send` throw a `Core\Mail\SendError` of kind `TryLater`. `answerMail('', { lost: true })` closes the connection before the server replies, so the kind is `Unknown`.
- `Core\Str::equals` checks whether two strings are equal, and makes no copy of either string. With `{ ignoreCase: true }`, upper and lower case letters are equal, so `"straße"` is equal to `"STRASSE"`. With `{ ignoreCaseByLetter: true }`, each letter is compared in lower case.
- The compiler can now show an info, a hint below a warning with a code that starts with `I`. `I1001` shows a clearer way to write a line that already runs fast, such as `Core\Str::equals` for `Core\Str::lower($a) == Core\Str::lower($b)`. `nvs check --fix` applies the fix, and an info never changes the exit status.
- Warning `W1040` shows a comparison that is never true. `Core\Str::lower($x) == "Admin"` is always `false`, because the result of `lower` never has a capital letter. `upper` and `fold` compared with a text they would change warn in the same way.
- A class constant array, and an array written in the code with only fixed values, is built once when the program starts. Each read uses this same array. When it has 8 or more entries, `Core\Arr::contains` finds a value in it in one step from the first search.
- On a server and in `Core\Test::request`, `echo` in `Core\Task::runAfterResponse` work goes to the log as one `info` record per callable. A test reads these records with `Core\Test::logs`. Under `nvs run`, the output still prints to stdout after the script ends.
- `nvs lsp` gives memory back when you stop working. After 30 seconds with no edit, it frees the check results of files that no open document uses, and it stops its extra threads. After 10 minutes, it saves every check result on disk and frees it.
- After 30 seconds with no request, `nvs serve` returns the memory it no longer uses to the system. After 10 minutes, it closes the database and other connections it kept open for reuse. It also unloads each program that no request used for 10 minutes, or for one hour in production.
- Memory no longer grows with use. After many requests, reloads or edits, `nvs serve` and `nvs lsp` use the same memory at rest as after the first one.
- `nvs check`, `nvs test` and `nvs serve` save what the compiler found for each file in the compile cache, the folder where Novis keeps compiled code. When you run one of them again, the compiler checks only the files that your changes can affect. In development mode, a server start with no changed file also uses the saved compiled code of every file.
- In development mode, `nvs serve` compiles only the changed files again when it loads a change. It keeps the compiled code of every other file, and the old and the new version of the program both use that code. On a program of 1,400 files, a reload now takes 3.0 s, and it took 4.2 s before.
- `nvs check --autoload-map` prints each folder with the features its `autoload` lines add to it. `nvs pkg fetch` writes an `autoload` line with only `code: true` for each package. Add a second line for a package folder to serve its routes or run its tests.
- When you type while `nvs lsp` works on a request, the server stops that work. It starts again with your new text. Before, it finished the old work first, and the editor waited for it.
- Find all references, rename and the type and call hierarchies in `nvs lsp` now check only the files that use the name. A search for a class or method name in the whole project checks no file and returns at once. Before, each of them waited until the server had checked every file of the project.
- In development mode, `nvs serve` sees a saved file at once. The operating system tells the server about the save, and the server compiles the change without waiting for `[opcache] revalidate_freq`. A production server, and a network drive, work as before.
- `nvs serve` stops a compile when a newer change makes it out of date, and starts the next compile at once. The next compile uses the work that the stopped one finished. A stopped compile does not replace the running program, and no request fails because of it.
- When `nvs reload` arrives while the server compiles, the server stops that compile and starts a new one at once. Every waiting `nvs reload` returns when the new compile ends. Before, the server finished the old compile first.
- `Core\Html::fromSource` turns HTML text that your program trusts into a `Core\Html\Markup` value, such as a mail template in a project file. It takes a written reason, as `Core\Html::toSource` does. A `tainted` text does not compile, so HTML read back from a database or a cache passes `Core\Taint::assertTrusted` first.

### Faster

- `Core\Arr::contains` builds an index of an array's values at the second search of the same unchanged array. Every later search finds the value in one step. This works for an array of 8 or more entries whose values are not arrays.
- `Core\Arr::keyOf` uses the same index as `Core\Arr::contains`. From the second search of the same unchanged array, it finds the key in one step. It still returns the key of the first entry that has the value.
- While you type, the VS Code extension sends fewer requests to `nvs lsp` and waits for one answer before it asks again. In the file list, it updates only the `C` (class) and `R` (routes) letters that changed. It notices a new `nvs` binary at once, without checking it every second.

### Fixes

- In development mode, `nvs serve` returns the old program's memory to the system each time it loads your changed code. Before, a server on Linux used up to 270 MB more memory after many changes. `nvs lsp`, the language server for code editors, also returns memory each time it finishes reading your project's files.
- A `foreach (... as inout $v)` loop inside another `inout` loop writes every value back to the outer array. Before, a write in the inner loop could change the wrong copy of the outer array.
- `Core\Mail::send` accepts a `tainted` address, such as one from a form, in its `cc`, `bcc` and `replyTo` options. `send` checks every address and throws a `RuntimeError` if one is not correct. The options of every `Core` function now follow the same `tainted` rules as its parameters.
- `nvs code rename` and the other commands that change files now compare each file with the text they read before they save it. If a file changed while the command ran, the command changes nothing and names that file. Before, it could overwrite your new edit.
- `nvs lsp` now notices when a `.nvs` file changes on disk, for example after `git checkout` or a change by another program. It checks that file again and shows its new errors. Before, it showed the old errors until you opened the file.
- When you close a file in the editor, `nvs lsp` checks the file only if you changed it. Then it also checks the files that use a changed declaration. Before, a close checked every program that loads the file.
- When `nvs lsp` starts on a project that did not change, it checks nothing again. It reads the project index that it saved in the data folder at the last run. Only the files that changed since then are checked.
- `nvs code rename` checks only the files it changes and the files that use a changed name. On a project that did not change since the last run, a query such as `nvs code refs` reads no file again.
- When several programs load the same files, `nvs serve` checks each changed file once when it loads your changes. Before, it checked the file once for each program.
- In the VS Code file list, a file shows a letter beside its name, such as `C` for a class. This letter now changes as soon as the file changes, also when it changes on disk.
- A server with `[debug.remote]` writes its `fingerprint` line to the log that `[log] target` names when it starts. Before, the line went to standard error only, and a service often loses that. In a JSON log, the record has the value in its `fingerprint` field.
- `Core\Mail::send` accepts a `tainted` address in its list of recipients, such as an address from a form or from a queued job. `send` checks every address, so a line break or a second `@` still throws a `RuntimeError`.
- A lookahead `(?=...)` checks the text that comes next without moving past it. In a `Core\Regex` pattern, a lookahead now keeps the first way it matches and never tries another. `Core\Regex::matches` now returns `false` for the pattern `(?=x|(x))\1x` and the text `xx`.
- The inline flag `(?i)` makes the rest of a `Core\Regex` pattern ignore upper and lower case. When `(?i)` is inside a group `(...)`, the flag now stops at the end of that group. In the pattern `(?=a)(a(?i)b)c`, the `c` after the group now matches only a lowercase `c`.
- In a pattern, `\xE9` is the character with the hexadecimal number E9, which is `é`. In a `Core\Regex` pattern with a lookahead, a lookbehind or a backreference, `\xE9` now matches `é`. Every escape from `\x80` to `\xFF` now matches its character in these patterns too.

### Internal changes

555 further commits: docs (350), chore (121), test (62), build (15), wip (4), refactor (3).

### Details

#### Features

- **after-response-output**: a request's after-response output is one log record per registration ([`405f375f`](https://github.com/novis-lang/novis/commit/405f375f31842aaa8d8c4b1b665f7bc64dfca8aa))
- **autoload**: a class gets rows and a listing only from the features of its folder ([`1bddcd4e`](https://github.com/novis-lang/novis/commit/1bddcd4e0196049a89ebf3c3b54f3f89978d067d))
- **autoload**: the call form parses, and each folder adds up the features of every line ([`8b14eb64`](https://github.com/novis-lang/novis/commit/8b14eb64230e070c6937e1fb63c36952e5ce5938))
- **class-values**: a class value is its name where text leaves the program, and a store throws naming as string ([`415636de`](https://github.com/novis-lang/novis/commit/415636de3bd1feee77d88a9dc714eafcb6608c71))
- **class-values**: a class value is stored under Tag::Class, and identity, hash, ?? and isset read it ([`a7545701`](https://github.com/novis-lang/novis/commit/a75457010ec78e1fb8c214ffc547a0e6c2e24daf))
- **class-values**: a class<T> slot checks the class its value names ([`d3539ab4`](https://github.com/novis-lang/novis/commit/d3539ab475de0ba21642b5ae16857ea57a2f5848))
- **cli**: a heap 1 reply counts the compiles that run, and a serve-mem rest waits for them ([`766d3db8`](https://github.com/novis-lang/novis/commit/766d3db8ff82af8483163d1a0875013816337e97))
- **cli**: a heap 1 reply names the bytes of code the mapped units have ([`f6e924dd`](https://github.com/novis-lang/novis/commit/f6e924dddc2dcdfe9184418abde583ce408840b3))
- **cli**: a reload lowers only the files whose lowering key moved ([`3d5c8269`](https://github.com/novis-lang/novis/commit/3d5c8269d4cc2411e6d971202a1d8657dde9a937))
- **cli**: a server start checks only the files whose stored records moved ([`49cc8602`](https://github.com/novis-lang/novis/commit/49cc8602ee1e0ac6bd64017fd7acb531715901f5))
- **cli**: a server start on an unchanged tree takes each file's lowered part from the store ([`c1bd62d7`](https://github.com/novis-lang/novis/commit/c1bd62d7da382e94a94ef211281101699e603f0e))
- **cli**: nvs check and nvs test start from each file's record in the store ([`5c08d38f`](https://github.com/novis-lang/novis/commit/5c08d38f1bc440f0470642ef79c531aac6a9d8d1))
- **cli**: nvs records and sends no usage data ([`6b023916`](https://github.com/novis-lang/novis/commit/6b023916de911ded4d7b671017c33dfc6ee8cd55))
- **cli**: the reload endpoint's heap line reads a server's live heap ([`6019055e`](https://github.com/novis-lang/novis/commit/6019055ece2464bcfbf154c8afdad05b5b601ef3))
- **cli**: the source watch thread rests after 30 s with no compile ([`d8e99cbe`](https://github.com/novis-lang/novis/commit/d8e99cbed6400b487743864512ea20c40901d591))
- **code**: the error warning names the files that have errors ([`6ae95c76`](https://github.com/novis-lang/novis/commit/6ae95c76964eb2bc186343ae70aa8b6753ac0f3c))
- **codegen**: a compile asks a stop test before each function and hands out none once it says stop ([`7e3947cb`](https://github.com/novis-lang/novis/commit/7e3947cbaaac091128f681813e7e206b499d3588))
- **codegen**: a copy count's site id is a relocation against its function's copy base ([`14e0a6b3`](https://github.com/novis-lang/novis/commit/14e0a6b3769afc5059ad8376e8bc952d51c6ea0b))
- **codegen**: a function whose IR and read declarations did not move is not emitted ([`290ec5bb`](https://github.com/novis-lang/novis/commit/290ec5bb298784fa4c3ee59f5fdebb69088f128d))
- **config**: development's `settle` default is 25ms ([`f05f7104`](https://github.com/novis-lang/novis/commit/f05f7104350a289d4a5bc59789f27efcefd678a9))
- **contains-index**: a class constant array and an all-constant literal are read from the core's built set ([`bce8ecc6`](https://github.com/novis-lang/novis/commit/bce8ecc67ead01264930d18f9cb4087725c6c8c4))
- **contains-index**: a second search of an unchanged array builds its value index ([`a0356a3b`](https://github.com/novis-lang/novis/commit/a0356a3b14c734a834f4d3a51ddef323711b7313))
- **contains-index**: each core builds a program's constant arrays once, with their index ([`9677bb9d`](https://github.com/novis-lang/novis/commit/9677bb9d269aadd1d88634dc119b9f67f11f7014))
- **contains-index**: the class constants bench reads a constant array, and the value-index rule is shipped ([`83efeb5b`](https://github.com/novis-lang/novis/commit/83efeb5ba4628d7d66890344a0d11b69c6f2b934))
- **core**: Core\Html::fromSource turns trusted text into Markup with a written reason ([`44aca734`](https://github.com/novis-lang/novis/commit/44aca734c94f8b65e99eed20de4dbcd1848fe0e6))
- **diagnostics**: an info is a severity below a warning, and I1001 names a clearer form ([`7c6d8407`](https://github.com/novis-lang/novis/commit/7c6d84076c2037c6ce2503493219eced3c30cb7e))
- **forms**: contains over keys or values is compiled as hasKey or as contains of the array ([`b940060e`](https://github.com/novis-lang/novis/commit/b940060ece2705cead133028c3713acc5d172fdd))
- **forms**: every applied form with a clearer written form raises I1001 with that form as its fix ([`0fd388f6`](https://github.com/novis-lang/novis/commit/0fd388f63d424f831c017a4a7b5c91f378cab2ae))
- **forms**: lower and fold comparisons compile as Core\Str::equals, and a literal no mapping returns warns W1040 ([`84531630`](https://github.com/novis-lang/novis/commit/84531630ea034749e07155e38e27f93dfaeea52a))
- **help**: the autoload help card lists each feature from the editor's table ([`f28cc920`](https://github.com/novis-lang/novis/commit/f28cc920fc4b3798db3951aa5e3a78de03fbd21d))
- **hir**: a walk resolves only the class-graph parts whose links moved ([`895d8cb8`](https://github.com/novis-lang/novis/commit/895d8cb8ea2e0ac0eb1d4690e74b60e41eed4717))
- **host**: a quiet core closes each pooled connection when its idle time ends ([`4d4d0190`](https://github.com/novis-lang/novis/commit/4d4d0190c5c6d282a3788cf4a55c6711f2056185))
- **host**: a server core with no work for 30 s hands its cached blocks back ([`0baaf8c3`](https://github.com/novis-lang/novis/commit/0baaf8c354f7aa73d00d0ab1fe9593d3bfd36ce4))
- **ide**: a client that cannot watch files gets the server's own watcher ([`007b990d`](https://github.com/novis-lang/novis/commit/007b990d50a829475d868c97558f57102d5b7a47))
- **ide**: a newer edit or a cancel stops a running request and an outdated edit's analysis ([`c0271f07`](https://github.com/novis-lang/novis/commit/c0271f0700c244112cb32afed8cd22f128d6f56d))
- **ide**: a request on a settled tree reads the store's revision and resolves no path ([`db375667`](https://github.com/novis-lang/novis/commit/db375667b5f10c3d8eca5f3ba00a2b556d16a754))
- **ide**: completion lists types from the index's type table and visits no file ([`f5cd15df`](https://github.com/novis-lang/novis/commit/f5cd15df7a431c23178068f94d267a4bc16939c2))
- **ide**: edits arrive as ranges, semantic tokens answer by range and delta, and lenses refresh only when moved ([`e24f68b1`](https://github.com/novis-lang/novis/commit/e24f68b1c1587b26f1008cbcf4d2cec90d22c33d))
- **ide**: nvs/fileKinds answers only what changed since the client's revision ([`bb7623dd`](https://github.com/novis-lang/novis/commit/bb7623dd6f0d50d989906b6fcb066798beb5f717))
- **ide**: references, rename and the hierarchies settle only the entries that use their name ([`9ffad2a5`](https://github.com/novis-lang/novis/commit/9ffad2a540249f5a09d3f46cbb8fe365f4a413f4))
- **ide**: the extension keeps one nvs/redactions request in flight per document ([`1f482c74`](https://github.com/novis-lang/novis/commit/1f482c7470a150093bc7ba84c02893c643da80de))
- **ide**: the extension watches its binary's directory and polls only where it cannot ([`ffd8c5a2`](https://github.com/novis-lang/novis/commit/ffd8c5a2512f4b4f9d277475739ca8bd7c285f46))
- **ide**: workspace/symbol reads a per-file name table and loads no file ([`4cbfc89a`](https://github.com/novis-lang/novis/commit/4cbfc89a1a100efa7f8a412a04520d2a88de8d11))
- **ir**: a file under the same key is linked from its stubs ([`37959847`](https://github.com/novis-lang/novis/commit/379598475e1c61b33319e9ae38d407fd0afcb1fe))
- **ir**: a function whose file was not lowered again is a stub the code generator keeps ([`57385bea`](https://github.com/novis-lang/novis/commit/57385bea34e78bc0c0609a3850e62dbb55ffe410))
- **ir**: a stub takes part in the effect summaries with the parts its function had ([`6ba16790`](https://github.com/novis-lang/novis/commit/6ba16790ef37634a6681fd5e94dcf03b1c399a3a))
- **kit**: a session's start deletes session folders past two weeks ([`f7651adb`](https://github.com/novis-lang/novis/commit/f7651adb8e1eb8b06f26a5367cec252126e23d67))
- **kit**: a stage takes at most its cap of sessions, then the loop holds ([`dc9fd971`](https://github.com/novis-lang/novis/commit/dc9fd97135fb3b8abdb95a3c348c1cec8cb91e21))
- **links**: a link reaches a route through the links feature, here or on another mount ([`49b7ae8e`](https://github.com/novis-lang/novis/commit/49b7ae8e2adefbcad267cabf9e5b2b19ee93a8b4))
- **lsp**: a close that changed nothing queues no entry and begins no run ([`ed56bb6a`](https://github.com/novis-lang/novis/commit/ed56bb6ae6e685b471ec7c87291cd4dd1113163d))
- **lsp**: a closed file's change marks it, and an unchanged file is not read again ([`d03cac1d`](https://github.com/novis-lang/novis/commit/d03cac1d3043a79a59bc6217960246f75847d0bf))
- **lsp**: a rebuild of the type table checks into a second table, and no request waits for it ([`d209baf7`](https://github.com/novis-lang/novis/commit/d209baf7393ecf8933f47b3e567dc9f78b132241))
- **lsp**: a refactoring checks only the files its edit reaches, once each ([`13dba397`](https://github.com/novis-lang/novis/commit/13dba397f9cef3400122d2ae5777da5b951aaa5f))
- **lsp**: a settle republishes only the open documents whose diagnostics changed ([`70d692a9`](https://github.com/novis-lang/novis/commit/70d692a91a32cb94355f99417f7b58b07e472c7c))
- **lsp**: a warm start indexes each changed file alone, and parses its graph once ([`a642f565`](https://github.com/novis-lang/novis/commit/a642f565c0800d8a65dcea13c0d60e009dd14bbe))
- **lsp**: a worker checks against the reads the server's graph recorded, and returns its own ([`1c6400df`](https://github.com/novis-lang/novis/commit/1c6400dfecdf48df05c6c4d20783b07be0ea1559))
- **lsp**: a worker result keeps every record whose reads did not move ([`e8d7d329`](https://github.com/novis-lang/novis/commit/e8d7d329834dee01e22a1d618bfa11e3c7159afb))
- **lsp**: after 10 minutes with no work the language server drops its whole analysis state ([`68f91954`](https://github.com/novis-lang/novis/commit/68f91954d7b1385877d93ff617229b39dd7b75a0))
- **lsp**: after 30 s with no work the language server frees every parse no open document needs ([`9470a0f3`](https://github.com/novis-lang/novis/commit/9470a0f3b46547729502cbd9f08fd7b2b6ca0b6c))
- **lsp**: an entry's unused-use and copy warnings are kept while what they read holds ([`1027c0a5`](https://github.com/novis-lang/novis/commit/1027c0a5ad1b47d47ee49f433a880aaf4659df39))
- **lsp**: nvs code loads the index by stamp and parses no file to load it ([`0b7180a5`](https://github.com/novis-lang/novis/commit/0b7180a5505fbc1f4690c346ad947e5cd10f222b))
- **lsp**: nvs lsp is a front that runs the analysis in a child and can replace it ([`67cd6344`](https://github.com/novis-lang/novis/commit/67cd63440ce5eb702e1535220499ba6d8c15e442))
- **lsp**: the change after the long idle reads its unchanged files' outputs from the store ([`095e0223`](https://github.com/novis-lang/novis/commit/095e02230e515313f25b16d0a7b278bfcae4a505))
- **lsp**: the change graph keeps each output's reads apart, and a change marks its file ([`d4b77ef2`](https://github.com/novis-lang/novis/commit/d4b77ef2ea9aef6984e376cd83bda73905cbc0ee))
- **lsp**: the editor says what every autoload feature adds, from one table ([`da432c0b`](https://github.com/novis-lang/novis/commit/da432c0b84f97c5b2dfcabcdb1c23e933c174ab4))
- **lsp**: the editor shows each folder's added features and which programs serve a route ([`468de77a`](https://github.com/novis-lang/novis/commit/468de77a33d3d39afae6b210e6358cacad45c566))
- **lsp**: the front logs its own heap at rest, and a replacement checks no file the store has ([`c031c960`](https://github.com/novis-lang/novis/commit/c031c9608f18ed2f20822369bf6c67ae7c518b86))
- **lsp**: the front replaces its child at the long idle, over its ceiling and after a crash ([`1e606394`](https://github.com/novis-lang/novis/commit/1e60639467a430546c3ca34375684d13328fe52e))
- **lsp**: the index work line names the run's duration after its counts ([`f8171872`](https://github.com/novis-lang/novis/commit/f817187210cad9e5e81a417e43203cbfdc4d4841))
- **lsp**: the server watches every .nvs file, and a closed file changed on disk is marked ([`497ebd8a`](https://github.com/novis-lang/novis/commit/497ebd8a905b7040b8cf2df5f74fea643c915027))
- **lsp-start**: --blocks dumps the language server's live blocks at each long idle ([`acf2acbc`](https://github.com/novis-lang/novis/commit/acf2acbcf4ca8426d5cbd71a17542e72246acaa9))
- **mail**: Core\Mail::send throws a Core\Mail\SendError that says whether to retry ([`06b847aa`](https://github.com/novis-lang/novis/commit/06b847aa92b22cf1ea18ada90ea1e2dd985f46dd))
- **mail**: [cache.shared] counts an account's limits, connections and pause across servers ([`8e8ea4f8`](https://github.com/novis-lang/novis/commit/8e8ea4f832a835454148f515c508c0ee4bbe75e4))
- **mail**: a throttle reply pauses every send of the account, and it restarts slowly ([`371eeaf3`](https://github.com/novis-lang/novis/commit/371eeaf325460b548ae5b7f00d59781f2f185951))
- **mail**: an account keeps to its [mail.<name>.limits] in one server process ([`112fd194`](https://github.com/novis-lang/novis/commit/112fd194dda6bd784f1a002b6adced0b2b97014f))
- **nv**: a full run's log says why each proof ran red or stayed owed ([`985d6c14`](https://github.com/novis-lang/novis/commit/985d6c1495d4fb3b031c28821795d3e022593b2d))
- **nv**: lsp-start closes files unchanged and sends changes in a burst ([`ffa3385c`](https://github.com/novis-lang/novis/commit/ffa3385c077b5513fbd76c5819872848bce08130))
- **nv**: lsp-start prints the memory of the language server's front and of its analysis process ([`047895d4`](https://github.com/novis-lang/novis/commit/047895d419c1250f6888bb747087e1628eebcf44))
- **nv**: lsp-start samples memory across edits and bounds its growth ([`43288a8c`](https://github.com/novis-lang/novis/commit/43288a8c19ec5b5b8d34a1793ac002096c93c3ee))
- **nv**: lsp-start times the largest answer through the front and without it ([`0496fad3`](https://github.com/novis-lang/novis/commit/0496fad32864d16265641b84abc47f1e78a44c95))
- **nv**: serve-mem --deploys proves a production deploy never answers from two versions ([`9595c3c8`](https://github.com/novis-lang/novis/commit/9595c3c80644578c5f1ac3e3f605d528dbf32e12))
- **nv**: serve-mem measures development-mode reloads, on Windows and on Linux in WSL ([`2ffc4610`](https://github.com/novis-lang/novis/commit/2ffc461058cabce591de19c8eb97300db74323c1))
- **nv**: serve-mem names the threads and splits resident memory by heap on Linux ([`7376aa7e`](https://github.com/novis-lang/novis/commit/7376aa7e26e02ef6227bbf9b362d0a045ac71774))
- **nv**: serve-mem prints each thread's CPU time and describes every round that adds a thread ([`2bbb7630`](https://github.com/novis-lang/novis/commit/2bbb76300d0a862cc658494c91eae2d7d4c93118))
- **nv**: serve-mem takes --exe, so one boot measures a baseline build and the current one ([`b19c89d0`](https://github.com/novis-lang/novis/commit/b19c89d0b3742e94f26649afacdc2b41412e9add))
- **nv**: serve-mem's --workers sets the copy's worker count ([`996e665d`](https://github.com/novis-lang/novis/commit/996e665d1d2b6cab2cd30551476b528cb9523b3e))
- **nv**: serve-mem's burst samples print the data folder's size and the mapped units ([`80819148`](https://github.com/novis-lang/novis/commit/808191488cd499461b2e8fbb9ef29a4c7301e99d))
- **nv**: the memory probes fail on the live heap's trend, and the private bytes get a warning and a hard bound ([`efaa43ba`](https://github.com/novis-lang/novis/commit/efaa43baabd4dced33f85d506da5d5ba7ccf0c0b))
- **nv**: the memory probes sample a process at rest after each burst, and bound the trend ([`fba1f66a`](https://github.com/novis-lang/novis/commit/fba1f66a840ccd87cb81114435112a8fd5363f8b))
- **queue**: Core\Queue::status returns a JobStatus with the next run and the last error ([`f75e9765`](https://github.com/novis-lang/novis/commit/f75e9765c785a6d7055e95c4074eb8e3b14184b6))
- **queue**: a job's error says when to retry, and a give-up dead-letters at once ([`621627de`](https://github.com/novis-lang/novis/commit/621627de750847fbd92016d1d95a32d9047251fb))
- **queue**: the attempt ceiling is maximumAttempts, in push's option and on JobStatus ([`0df0390c`](https://github.com/novis-lang/novis/commit/0df0390ce6bbc2d26ebac44999dcbe5a15487840))
- **registry**: a registry key is an Ed25519 and ML-DSA-65 pair, and a note opens only when both verify ([`21af86ac`](https://github.com/novis-lang/novis/commit/21af86ac599011b83075385ccb6cbdc29586c273))
- **reload**: a reload writes the store after the swap and asks the disk about no entry ([`18abf33a`](https://github.com/novis-lang/novis/commit/18abf33a75dda282f7e0572bc85bb4021c44dabb))
- **reload**: the program reloaded record counts files lowered, functions emitted and bytes placed ([`13e248fc`](https://github.com/novis-lang/novis/commit/13e248fc3b27f5ac5828f4a308eed00b18c767bf))
- **runtime**: the allocator's pool sits on mimalloc in secure mode in optimized builds ([`cf4a0280`](https://github.com/novis-lang/novis/commit/cf4a028024d9fa6861c0170e064bb4aa8fb0ae94))
- **runtime**: the process's live heap is one exact sum over every thread ([`45514fc6`](https://github.com/novis-lang/novis/commit/45514fc6d88b34a68ef9bdf2c70f3d025c0bc24a))
- **serve**: a development server leaves a directory on a file system without events to the timed check ([`5dcc1e19`](https://github.com/novis-lang/novis/commit/5dcc1e19085ae77c95e628fa43885bffb6e67f9c))
- **serve**: a development server sees a saved file through the system's file watcher ([`5ce6a9dc`](https://github.com/novis-lang/novis/commit/5ce6a9dc85a7c985f2a7faa296a6adbddf0d5fd8))
- **serve**: a development server's file watcher wakes the configuration check on a saved configuration file ([`fbf4407f`](https://github.com/novis-lang/novis/commit/fbf4407f8a635fc56b432892194b492d127f1345))
- …and 23 more, in the full changes below.

#### Fixes

- **asan**: the foreign-stamp test frees its object, and CI symbolizes leak reports ([`b157d6e8`](https://github.com/novis-lang/novis/commit/b157d6e824958d11f4af46e83ddd77d96ffbf3be))
- **autoload**: Core\Command::run and nvs test scan the folders with commands and tests ([`d48ad4b3`](https://github.com/novis-lang/novis/commit/d48ad4b380b75ce70211d396ba307537ac5aa433))
- **autoload**: a generated autoload line has the formatter's layout ([`71344b60`](https://github.com/novis-lang/novis/commit/71344b607c4b0b61773f234c86174d951fa3d829))
- **cache**: a compile with nothing kept after an edit lowers only the edited file ([`a8d6fa05`](https://github.com/novis-lang/novis/commit/a8d6fa059b82fef73e4a5eabcecef487fec5a922))
- **cache**: a store draws its temp name from the system generator and keeps no per-thread state ([`b742e9fa`](https://github.com/novis-lang/novis/commit/b742e9fa5bca647926306024faebf2c0807a220c))
- **check**: a file the walk loaded keeps its canonical key, so nvs check resolves each path once ([`f7d1bc9c`](https://github.com/novis-lang/novis/commit/f7d1bc9c8e104fd40ea86e7bfe57e80b04d5f36c))
- **cli**: a compile a request makes is counted against the process, not the request ([`63b6ee9a`](https://github.com/novis-lang/novis/commit/63b6ee9aa6a6fc81bbdf3702c766d1bdc6aa29ba))
- **cli**: every reload's check runs on one long-lived thread ([`9cfccaa8`](https://github.com/novis-lang/novis/commit/9cfccaa8f7173e5230ec6ebe6214516a32d01997))
- **cli**: the reload-count cases run a server whose only check is nvs reload ([`eec832b5`](https://github.com/novis-lang/novis/commit/eec832b5d9db7408370f6b59fe5cf437406979e5))
- **code**: a rename refuses a file that changed after its analysis read it ([`cde699cf`](https://github.com/novis-lang/novis/commit/cde699cfd96fa0082a096982cd172bbeea1cb4c3))
- **codegen**: a compile returns once every thread it started has ended ([`a5ae74e4`](https://github.com/novis-lang/novis/commit/a5ae74e4055ad8ed5b7371a6de655e76dc204526))
- **contains-index**: a task reads its request's constant arrays ([`7a2004df`](https://github.com/novis-lang/novis/commit/7a2004dfcb4de9d34d0a4e6a3e18a1069a87c719))
- **core**: Core\Html::attributes writes no space before its first attribute ([`52fd9b5f`](https://github.com/novis-lang/novis/commit/52fd9b5fb097bf53108f53669a06bcc843ff43fc))
- **covws**: a crate whose compile comes through an argument file has coverage counters ([`3b6d9555`](https://github.com/novis-lang/novis/commit/3b6d9555c6c53c768636896525cab17fd8ab1405))
- **debug**: a server writes its remote debug fingerprint to [log] target at start ([`495ed773`](https://github.com/novis-lang/novis/commit/495ed773af376f053c12683ca828b1a4958c5be1))
- **debug**: an outbound event starts before the events it encloses on every clock ([`95a071d7`](https://github.com/novis-lang/novis/commit/95a071d71e204ebf67941daeb47993ab7f41d918))
- **deps**: calamine is 0.39 past RUSTSEC-2026-0628, and pin-project-lite 0.2.19 is no longer yanked ([`c54d7d77`](https://github.com/novis-lang/novis/commit/c54d7d770d34fdde688579df908807aabe94a626))
- **deps**: every lockfile takes serde_json 1.0.157, past RUSTSEC-2026-0649 ([`c30682e1`](https://github.com/novis-lang/novis/commit/c30682e1bfc80e94f093975e093d2b0f800084a5))
- **deps**: wasmtime is 50.0.4 and cranelift 0.137.4, past RUSTSEC-2026-0633 to -0648 ([`4dd94ddd`](https://github.com/novis-lang/novis/commit/4dd94ddd91e78fb86528bab844dff7ffb2d36c26))
- **gate**: the full gate is green over five goals, and Core\Queue\State is its own enum ([`269a7cb0`](https://github.com/novis-lang/novis/commit/269a7cb0a1a5c17f9bf73c507ff8aaac597b5417))
- **hir**: a qualified name holds the same bytes as its clone ([`2f9c9402`](https://github.com/novis-lang/novis/commit/2f9c9402bcbb493016c1d8ef6a7d6166414cd1f9))
- **host**: a blocking pool busy at its core's rest ends once its last job ends ([`9adc60e6`](https://github.com/novis-lang/novis/commit/9adc60e6d2e08f2dfd804ed3c3e3264d687e67b2))
- **host**: a core frees every idle task stack at its long idle ([`2d2d8220`](https://github.com/novis-lang/novis/commit/2d2d82206dfedd2256b7d0a5bdef5fe979dd257e))
- **host**: a core's rest ends its idle blocking pool and the pool's threads ([`9b75a508`](https://github.com/novis-lang/novis/commit/9b75a508ce96970bf7dd9b5b7515c3cb10d74835))
- **host**: the watchdog makes the macOS clock reader's lock as it starts ([`406c5b84`](https://github.com/novis-lang/novis/commit/406c5b84afc5652cfcc318a24183a290919d9f7b))
- **ir**: a keyed read whose key is built is released by its consumer ([`0364303f`](https://github.com/novis-lang/novis/commit/0364303f885ece4786cdb622241299dae5864a53))
- **ir**: the checked build's stop releases the value it read ([`f7b74e75`](https://github.com/novis-lang/novis/commit/f7b74e75a4687d3b99efc2f0ef81426501d6e8c9))
- **kit**: the stage cap counts and holds work sessions only ([`6bc2408f`](https://github.com/novis-lang/novis/commit/6bc2408f768f6d51973982f12a15af9d24788a4d))
- **lower**: a nested inout foreach keeps every enclosing subject it writes through to ([`3bbfda27`](https://github.com/novis-lang/novis/commit/3bbfda272c8f8efb49ad8d57e7bac65bd58ea939))
- **lsp**: `?->` on a nullable value completes its class members ([`761d4452`](https://github.com/novis-lang/novis/commit/761d4452e83c2710f62d7fad0871fe083f1c61ee))
- **lsp**: a class name that starts a statement completes its static methods after `::` ([`b5e1f46c`](https://github.com/novis-lang/novis/commit/b5e1f46c26d7b90076f6e7753ded6cd3dcc463a0))
- **lsp**: a deleted file reaches its readers on Windows, and a created file is indexed when it is created ([`ac287f70`](https://github.com/novis-lang/novis/commit/ac287f70b1869e4127a96276f69560eaa1bc7eb8))
- **lsp**: a file checked for the first time starts no rebuild of the type table ([`f7ce46bf`](https://github.com/novis-lang/novis/commit/f7ce46bf6b5af1dd8461fa82fec7507a02e34a67))
- **lsp**: a file whose owner waits to index it again stays the owner's ([`a69c921a`](https://github.com/novis-lang/novis/commit/a69c921aaa078753b55d70954ae01680b6e3692c))
- **lsp**: a kept analysis holds no copy of the texts, and a worker's text read before a change is not filed ([`831c9521`](https://github.com/novis-lang/novis/commit/831c95218b6452ec0780b7a18e5b7f7da5d1fd64))
- **lsp**: a lender keeps the layout a clone of it has ([`a9787bd4`](https://github.com/novis-lang/novis/commit/a9787bd47b116f05a794fdab5402afd52bfa37ff))
- **lsp**: a long idle's block dump comes after the work counter frees the last message ([`04aa3ac1`](https://github.com/novis-lang/novis/commit/04aa3ac16cd4fdb6e91805374063c595801fb7ac))
- **lsp**: a parse cache drops its own parse of a file's old text ([`6fae7955`](https://github.com/novis-lang/novis/commit/6fae79551bd066588eadfb1d2fbd8eb668132d40))
- **lsp**: a public method is not greyed while a file changed on disk waits to be indexed ([`494b06ff`](https://github.com/novis-lang/novis/commit/494b06ff9e3dfdfc74ce6a8cb828d8bbbd10c83f))
- **lsp**: a request resolves no path on a settled tree on Linux and macOS ([`b366c0bc`](https://github.com/novis-lang/novis/commit/b366c0bc3139fdc230388476a6bf27b2ee42510b))
- **lsp**: a request that reads declarations first indexes the files changed on disk ([`24875565`](https://github.com/novis-lang/novis/commit/24875565ec05a8c0189359b97df14795886b6fea))
- **lsp**: a server at rest gives the memory its last work freed back to the system ([`517e5ce4`](https://github.com/novis-lang/novis/commit/517e5ce49c67ed9a9abf1ced3caf2ce743fb494f))
- **lsp**: a settled graph keeps no list of the last check's files ([`1e46e846`](https://github.com/novis-lang/novis/commit/1e46e846c1b3dd7a2ed279b7a91b092b81a6b864))
- **lsp**: a settled index frees the pins copy it kept for the next job ([`267b2707`](https://github.com/novis-lang/novis/commit/267b2707f6e7541ec531b11162418f4891e45e4c))
- **lsp**: a worker's text of a file that is marked now is not filed ([`903422ae`](https://github.com/novis-lang/novis/commit/903422aec512de4d6bc3b0b513a38519ab0952dd))
- **lsp**: after the long idle the language server's live heap is its baseline to the byte ([`15fdc8a2`](https://github.com/novis-lang/novis/commit/15fdc8a2a9c995f578a7941833cac30120ccd5f8))
- **lsp**: each postings table rests at the size its names need ([`c3e1a0bc`](https://github.com/novis-lang/novis/commit/c3e1a0bcfda7c6f6d0e49d0be1aa0d7d69c7387c))
- **lsp**: signature help shows an unclosed call and a `new`'s constructor ([`8c5958c1`](https://github.com/novis-lang/novis/commit/8c5958c1437c0549e8eaeff698d2c7080a23ca66))
- **lsp**: the long idle gives a closed library's files back to the program that reads them ([`f10a9c9b`](https://github.com/novis-lang/novis/commit/f10a9c9b742963e5bcbea871d96b929b4a833960))
- **lsp**: the long idle gives the lenders one layout, so a walk's rest does not depend on which file it walked first ([`ec6249f5`](https://github.com/novis-lang/novis/commit/ec6249f5df4144aa899066153ab6dcf0dd9d1d0d))
- **lsp**: the long idle shrinks every index record, so a warm start rests flat ([`909deff2`](https://github.com/novis-lang/novis/commit/909deff2c512938b85b9f20bc46becb5e28eae0f))
- **lsp**: the long idle writes the index it moved before it logs its line ([`c57b2ad9`](https://github.com/novis-lang/novis/commit/c57b2ad995bc066a172a4f3ad86a49edc6d4dfa6))
- **lsp**: the rest lines give the process's exact live heap ([`85056188`](https://github.com/novis-lang/novis/commit/850561885ee6882c4e48e97265cf729d3fce8844))
- **lsp**: the server logs its live heap at rest, and lsp-start bounds the walks' growth on it ([`2e42a931`](https://github.com/novis-lang/novis/commit/2e42a93198f3a8d19366a3c90c51ef53c37b725f))
- **miri**: two test helpers point into their box after it moves, and malloc_trim is not called under Miri ([`192f0c62`](https://github.com/novis-lang/novis/commit/192f0c62ee94fbc181296890def7ad8249ea951b))
- **nv**: a --linux lsp-start keeps its tree and data folder in the WSL copy ([`00cae7f9`](https://github.com/novis-lang/novis/commit/00cae7f96a98c5fd0b142c946f24942fa5e45545))
- **nv**: a --linux run builds nothing on an unchanged tree ([`ca63c8d3`](https://github.com/novis-lang/novis/commit/ca63c8d3f529f92860d227f30182fe2b6d0fa522))
- **nv**: a bench's relative --nvs path is resolved before it is spawned ([`2f1f5063`](https://github.com/novis-lang/novis/commit/2f1f50635ce8da7eacf792c70a9a5b687bb00085))
- **nv**: a walk's memory sample waits until the server has handled the walk ([`a04c77ab`](https://github.com/novis-lang/novis/commit/a04c77ab2f183093b3a56e82e853dc5230a75d74))
- **nv**: lsp-start bounds the rise from walk --warm, and stage 9 holds 50 MB after walk 100 ([`9cfd0935`](https://github.com/novis-lang/novis/commit/9cfd093594523d051cd5aa0a6b8c86cab551d4d1))
- **nv**: lsp-start keeps none of the server's protocol output, so ten bursts of walks fit ([`c09f7365`](https://github.com/novis-lang/novis/commit/c09f73652ecfb55778f59ffeff86c2ff94b594a4))
- **nv**: lsp-start's limit on the server's run grows with its walks, edits and closes ([`0ad97b9f`](https://github.com/novis-lang/novis/commit/0ad97b9f4132885bcb2468c4d15c247754f9afe7))
- **nv**: serve-mem builds the release binary of the tree before it measures on Windows ([`ed503c6a`](https://github.com/novis-lang/novis/commit/ed503c6a4a1fedcd4ca06d267ecedf8909ab9168))
- **nv**: serve-mem's reload phase bounds its quiet sample and prints each reload's wall time ([`d2c389c2`](https://github.com/novis-lang/novis/commit/d2c389c2da0c2bd618c2aacd1ab3cadc43bf9b39))
- **nv**: the copies tree's relative file reads climb to the registry's root ([`44113c0e`](https://github.com/novis-lang/novis/commit/44113c0eadb958305c2092adadb8d36a29ac8de6))
- **nv**: the copies tree's scheduled jobs read copy 1 and compile ([`9ced6f6b`](https://github.com/novis-lang/novis/commit/9ced6f6b36a16ee4facdb90e290a09f4bd71f4f2))
- **nv**: the disk sweep reads every build directory's live set from cargo's fingerprints ([`e18428e6`](https://github.com/novis-lang/novis/commit/e18428e6468ec2d48ff4dde6c30ea158e73d7794))
- **nv**: the rest checks read the private bytes from bursts 4-6 to 8-10 ([`17b076a7`](https://github.com/novis-lang/novis/commit/17b076a72bee65f1ce74c8433f71bc0e04d93453))
- **nv**: the resting-memory probes move past the long idle, not only the short one ([`38dc87a7`](https://github.com/novis-lang/novis/commit/38dc87a73debfd70252133ed7362fde50f498250))
- **pdf**: letter spacing puts no room beside an inline box's edge ([`358b1f28`](https://github.com/novis-lang/novis/commit/358b1f2817c86457cf669fae758650b5a10cb6a3))
- **queue**: status builds only the last error, and a test's mail answer comes before its pause ([`06dfc67b`](https://github.com/novis-lang/novis/commit/06dfc67b38e0de38006a66b4d4953d2a62857b8b))
- **release**: the notes write a site link as a full URL, so CHANGELOG.md's links resolve ([`50d6fc8a`](https://github.com/novis-lang/novis/commit/50d6fc8a092f48f46b9cdea9a4f6274e668a7a45))
- **reload**: the reply that ends a chain counts what a stopped check swapped ([`4bb011dc`](https://github.com/novis-lang/novis/commit/4bb011dc0b7ee4fb151764e0b019a2ef33087e7f))
- **rules**: the autoload rules name only conformance cases the tree has ([`30fd3a92`](https://github.com/novis-lang/novis/commit/30fd3a92c24acb39b684985d01f4aee97ec3c56b))
- **runtime**: a collect at rest purges what it freed, so the rests stop swinging ([`951ced93`](https://github.com/novis-lang/novis/commit/951ced93e53b5011171a27ca9f377e0c89e82e61))
- **runtime**: a crossing from under the memory ceiling is refused in front of itself again ([`7748eea3`](https://github.com/novis-lang/novis/commit/7748eea34d61f07f70c8abf16e63a421c68daf63))
- **runtime**: a fault dropped before it is recorded frees its slot values ([`77c2ef72`](https://github.com/novis-lang/novis/commit/77c2ef72fb23ef67083b6bbe570dd091cbb24797))
- **runtime**: a file watcher's thread keeps no cached block and gives its pages back after each event ([`20d737af`](https://github.com/novis-lang/novis/commit/20d737af9b94f7e2443deb373203525f5da1351f))
- **runtime**: a request near its memory ceiling collects its cycles before it crosses ([`fbec4c3e`](https://github.com/novis-lang/novis/commit/fbec4c3e23c3973155a2d73cc0537e0c25ba36ff))
- **runtime**: a small crossing asked from under the memory ceiling is collected before the limit decides ([`353f23f0`](https://github.com/novis-lang/novis/commit/353f23f03373c612fc195b2c93d0abe1352edf09))
- **runtime**: a thread that ends shuts its block cache, so its last frees reach the heap ([`92f9460c`](https://github.com/novis-lang/novis/commit/92f9460ca1bc12f950f39ba64d8b0f06577dfe21))
- **runtime**: a thread that gives its freed memory back empties its block cache first ([`23015d6a`](https://github.com/novis-lang/novis/commit/23015d6aa42a9645d945dec6829626b1ff527b9e))
- **runtime**: a thread's empty-array singleton is freed when the thread ends ([`1e2793a9`](https://github.com/novis-lang/novis/commit/1e2793a99588f5da44cce36e2b3e7ba55864366c))
- **runtime**: an ending thread and the language server's settled run return their freed pages ([`1fd2bbfc`](https://github.com/novis-lang/novis/commit/1fd2bbfc9aaf01c6cec5247519f59dac7fae11ba))
- **runtime**: an erased or keyed read gives an owned reference on both routes ([`185233c8`](https://github.com/novis-lang/novis/commit/185233c88daa755ea23482bca55b24acbf8af47a))
- **runtime**: giving freed memory back also trims glibc's arenas on Linux ([`ce92dc41`](https://github.com/novis-lang/novis/commit/ce92dc4188d253d207592cdf6d0490e6d5ba6049))
- **runtime**: mimalloc asks for no huge pages, and a server returns freed pages after each compile ([`877edad3`](https://github.com/novis-lang/novis/commit/877edad3a62cb122942b238ce53b984edd55d887))
- **runtime**: the allocator note names the alloc module in plain code, so a debug cargo doc resolves ([`1075383a`](https://github.com/novis-lang/novis/commit/1075383a962421c2a6e76bbc2065b8aa4e9a34af))
- **runtime**: the heap-error handler denies a panic in its own body ([`b4062e53`](https://github.com/novis-lang/novis/commit/b4062e5323298045eb1a83d2ddbdeb1f02277b63))
- **runtime**: the long idle empties the caches that grow with configured names ([`92f24c05`](https://github.com/novis-lang/novis/commit/92f24c05ba52bd5d569459b6d3f19f57992fff02))
- **schedule**: a reload before the ticker's first pass runs its reload entries ([`f043b1d4`](https://github.com/novis-lang/novis/commit/f043b1d4d79ff7a398ea03e288ed0a29c90c9d1a))
- **serve**: a caller behind a stopped compile claims the key again, so a change is compiled once ([`cbba9121`](https://github.com/novis-lang/novis/commit/cbba9121496569e2e95a7eedac91573098b87ead))
- **serve**: a heap reading never runs beside a reload endpoint thread that is still starting ([`66e264c2`](https://github.com/novis-lang/novis/commit/66e264c27ddb3487a92620e19d7d2a3bab54021c))
- **serve**: a heap reading waits until every earlier endpoint connection's threads ended ([`dd194d6d`](https://github.com/novis-lang/novis/commit/dd194d6da22b65e52aea3115505ade2567dec90b))
- **serve**: a reload wakes the watch thread, so the mount rescan frees the replaced tree at once ([`4103386a`](https://github.com/novis-lang/novis/commit/4103386ae2300a2b2abc2eb274b05ddfaaece8f0))
- **serve**: a second compile of a path waits for its front-end session ([`f1b4defe`](https://github.com/novis-lang/novis/commit/f1b4defe1cf30549b4be7e11f914635bfa7f74aa))
- **serve**: a serving core makes its read scratch at its start ([`1e5f262c`](https://github.com/novis-lang/novis/commit/1e5f262c435ac8cc95ad3bcd8dfc252e15cc2d81))
- **serve**: a serving core makes the rest of its first-request state at its start ([`28545d66`](https://github.com/novis-lang/novis/commit/28545d66c20d9190e9ff436ebccd1452ec337c7c))
- **serve**: a stopped compile and an ending code-generation thread return their freed pages ([`a674aebc`](https://github.com/novis-lang/novis/commit/a674aebc98e9e016aec0d1535433f93ddf0515e9))
- **serve**: an idle core frees the unit a swap replaced ([`a313fdc0`](https://github.com/novis-lang/novis/commit/a313fdc0a59f964e2899aed868e450d17a25d9b4))
- …and 31 more, in the full changes below.

#### Performance

- **autoload**: the map adds up each folder's features in linear time ([`dc8a4153`](https://github.com/novis-lang/novis/commit/dc8a415317c80a71f5a74d5e936968e705c44e4d))
- **class-values**: every member figure the class-value work made stale is measured again ([`282f857d`](https://github.com/novis-lang/novis/commit/282f857d9870c3be0302bec6fd7207c3876ae9e2))
- **cli**: under incremental, a reload places only the source files whose code moved ([`225cab84`](https://github.com/novis-lang/novis/commit/225cab84a816f409d07ee51fdb8279bf3610a675))
- **codegen**: a reload builds a class layout only where the class moved ([`121e04b1`](https://github.com/novis-lang/novis/commit/121e04b171a9b091cb15ac1ed1f4763d0e638808))
- **codegen**: an incremental compile builds each class descriptor once ([`be7535b7`](https://github.com/novis-lang/novis/commit/be7535b7b5d9b7a1eda6e84134eddd9e94419537))
- **contains-index**: every Core\Arr perf figure is measured on the value index build ([`e8afe93f`](https://github.com/novis-lang/novis/commit/e8afe93fdf8b59c3ae400fa8f302a7d17da93977))
- **contains-index**: the classes and testing features are measured on their rendered chapters ([`fdda8329`](https://github.com/novis-lang/novis/commit/fdda83293520149e490a92a15a2b4d2eb24bba02))
- **host**: a core's completion port has room for 64 queued sockets from its start, on Windows ([`dbecff96`](https://github.com/novis-lang/novis/commit/dbecff9640d37e3abd5390aaf81d6de5415b3b4f))
- **host**: a core's reactor reserves room for 64 waiting tasks ([`43ea9ba4`](https://github.com/novis-lang/novis/commit/43ea9ba422ef8ee7402215acdddf78321721fe9d))
- **lsp**: a graph's entry reads the cached statements, so a lean session parses it once ([`7f348c97`](https://github.com/novis-lang/novis/commit/7f348c97a664ee135a2deba40f852f296e290e5a))
- **option-marks**: the Process and Http members are measured against their marked rows ([`c2b96d1c`](https://github.com/novis-lang/novis/commit/c2b96d1c6bb00fa7cbc236dc3b9d58475c716e86))
- **proofs**: the Core\Html, Core\Http, Core\Process and Core\Test members are recorded again ([`de3f05b6`](https://github.com/novis-lang/novis/commit/de3f05b60684da81651eac788bb8081946510e0f))
- **proofs**: the programs chapter's figures are recorded again ([`b469e834`](https://github.com/novis-lang/novis/commit/b469e834aedc28a4935e9b03f724cd6aeb0cd0d6))
- **proofs**: the time, test, mail and CLDR members are measured at jiff 1.1 ([`8391a4df`](https://github.com/novis-lang/novis/commit/8391a4dff2af3c42ed923a489ce9bc9bbf78d40b))
- **queue**: every queue member is timed again after the maximumAttempts rename ([`a84abcf8`](https://github.com/novis-lang/novis/commit/a84abcf82b947768f751eabc439bbb6c0c801e27))
- **queue**: the queue and mail address members are timed on the release binary of the tree ([`6d66b8ba`](https://github.com/novis-lang/novis/commit/6d66b8ba27a9f42290d2c2b62a7af6fa5105ff45))
- **serve**: the kept graph's parses keep no trivia or syntax index ([`64a6b192`](https://github.com/novis-lang/novis/commit/64a6b192d366df040d64f11b98c591e76f8b907d))
- **start**: the store --data places is opened in a store phase of its own, after the configuration ([`449ec68e`](https://github.com/novis-lang/novis/commit/449ec68ed313962e401694d38d872647eb25f695))

#### Formatter

- **fmt**: an autoload line's options bag is one line or one key per line ([`446eb8ee`](https://github.com/novis-lang/novis/commit/446eb8ee5557fcad5af2ad9084bc802e3467f7bd))
- **fmt**: every crate's source is rustfmt's format ([`9d988563`](https://github.com/novis-lang/novis/commit/9d98856384f1532803b8be2943b8aa229fe8cbff))
- **fmt**: the agent test and the resolved-key count are formatted by rustfmt ([`655d2ed1`](https://github.com/novis-lang/novis/commit/655d2ed1beb8bc0e529ea58ef8e21482c28288fa))
- **fmt**: the call-form fixtures and links.rs have rustfmt's layout ([`56da76cc`](https://github.com/novis-lang/novis/commit/56da76ccabf3664e3c16a8b743e324330aaa453e))
- **fmt**: the heap test's rest assertion is formatted by rustfmt ([`105e1d8e`](https://github.com/novis-lang/novis/commit/105e1d8e889ca205f4a1a7c954c3495bed491da4))
- **fmt**: three files the sweep touched are rustfmt's layout again ([`540671b5`](https://github.com/novis-lang/novis/commit/540671b5b5c272a3a533d32dfdf25bfeece6b483))

[Full changes](https://github.com/novis-lang/novis/compare/v0.0.6...v0.0.7) — 833 commits.

## [0.0.6] - 2026-11-30

### Security fixes

- `Core\Config::set` changes only the settings on one list, and the page of `Core\Config::set` shows the list. A name you write in the call that is not on the list gives the error `E0667`. A template string that no name on the list fits gives the warning `W1037`. Remove each call that sets a name not on the list. Such a call cannot change anything.
- Every use of a revoked object (an object after a call to its `revoke()` method) throws `RevokedObjectError`. This includes `.=` on a property, an `inout` property argument, a call of a method reference and `isinit`. It also includes a conversion to a string, a comparison, a `foreach`, a delegated method and a `static` call through the object.
- Some decoders take a type, such as `Core\Json::decodeAs` and `Core\Request::jsonAs`. They check every class inside a shape or an array of that type, at any depth. `Core\Request::jsonAs`, `queryParametersAs` and `formFieldsAs` give the error `E0810` when such a class has a plain `string` property. Write `tainted string` on each string property of a class that a request decoder reads.
- `Core\Uri::encodeComponent` throws a `LogicError` when its argument is exactly `.` or `..`. In a path, such a segment changes which resource the URI names. Check the value before you encode it. For a query value, use `Core\Uri::withQueryParameter` or `Core\Uri::buildQuery`.
- The output of a child process is `tainted bytes`. The version text of a database server and the name an LDAP server returns are `tainted string`. Another program or a server writes this text, so it may contain input from outside. Write `tainted` on the variable that keeps the value. Before the value goes into a path, a query or a command, convert it with a check such as `as ?int`. Or use the method that makes it safe there.
- `Throwable::$message` is `tainted string`, because some error messages contain input text. The text of a `Core\Ldap\Filter` and of a `Core\Ldap\Dn` is `tainted string` too. Write `tainted string` on a variable that keeps an error message or the text of a filter or a DN.
- `Image::encode`, the pixels of `Image::raw`, each file of `Image::encodeVariants` and the result of `Pages::merge` are `tainted bytes`. An image or a PDF file may be an upload. `Font::fromBytes` takes `tainted bytes`. Write `tainted bytes` on the variable that keeps the result. A response body, a file and storage all take `tainted bytes`.
- Each task that `Core\Task::all` runs has the same capabilities and the same memory limit as the code that calls it. A task that needs more memory than the limit does not get it.
- `Core\Serialize::decode` gives a revocable object that is in no collection. Encoded data cannot change which collections contain a revocable object. Data that tries throws a `ParseError`. Encode the objects again with `Core\Serialize::encode`.
- A `[[restrict]]` rule covers every use of a class or method: a union type, `static::NAME`, a default value, an attribute argument and a route link. A package can restrict only its own code and the code in `Core`. A rule for any other code gives the error `E0665`. Move a restriction on another package's code into that package, or into your application's `package.toml`.
- In development, the server checks the `Host` header of every request from a proxy on this machine. This check does not use `X-Forwarded-For`. The `421` response has a text body that names the host to add to `development_hosts` in the `[server]` block. Add the host name your local proxy sends to `[server] development_hosts`.
- `Core\Test::answerHttp`, `Core\Test::answerSocket`, `Core\Test::tlsSession` and `Core\Test::scriptAnswers` throw a `LogicError` in a request, a connection, a scheduled task and a queued job. They work in a test, and in a request or a program that a test starts. They also work in a command-line program. Call these methods only in a test or in a command-line program.
- A file that a response sends with `Core\Response::sendFile` counts toward the test's memory limit. A file that does not fit ends the test with a memory error.
- A `ParseError` from `Core\Json::decodeAs` lists at most 64 issues. When there are more, the last issue says that more follow.

### Breaking changes

- The `[http.client.tls]` block is now `[tls.client]`. Its keys set the trusted certificates and the lowest TLS version of every outbound connection: HTTP, mail, LDAP, databases and the shared cache. When a certificate is not trusted, the error names the setting that fixes it. Rename the block: write `[tls.client]` where you wrote `[http.client.tls]`. The keys `roots`, `min_version` and `keylog` are the same.
- `Core\Mail::send` takes one body. A `string` is sent as plain text, and a `Core\Html\Markup` is sent as HTML with a plain text made from it. The `html` option is removed. Pass the HTML as the body: write `Core\Mail::send('shop', $to, $subject, $html)` where you wrote `Core\Mail::send('shop', $to, $subject, $text, html: $html)`. Use the `text` option only to replace the plain text Novis makes.
- `Core\Db::Tls` and the `tls` setting of `Core\Db::open` are removed. A connection to a database server is always encrypted, and its certificate is checked. Leave out `tls`. To change the certificate check, use `tlsCa`, `tlsPin`, `tlsVerifyHost: false` or `tlsVerify: false`, and grant the host in `[capabilities.tls]`.
- The `Core\Response` methods that send a body now start with `send`: `sendJson`, `sendHtml`, `sendText`, `sendBytes` and `sendSlotted`. `startStream` starts a streamed response. The old names were `json`, `html`, `text`, `bytes`, `slotted` and `stream`. Write `Core\Response::sendJson($data)` where you wrote `Core\Response::json($data)`, and the same for the other five methods.
- `Core\Request::queryParameter`, `queryParameters` and `queryParametersAs` read the query string. `formField`, `formFields` and `formFieldsAs` read a submitted form. The old names were `query`, `queryArray`, `queryAs`, `post`, `postArray` and `postAs`. Write `Core\Request::queryParameter('page')` where you wrote `Core\Request::query('page')`, and `Core\Request::formField('email')` where you wrote `Core\Request::post('email')`.
- `Core\Sse::startStream` starts an event stream, and `setRetryDelay` sets how long a browser waits before it connects again. The old names were `stream` and `retry`. Write `Core\Sse::startStream()` where you wrote `Core\Sse::stream()`, and `$stream->setRetryDelay($after)` where you wrote `$stream->retry($after)`.
- `Core\Metrics::setGauge` sets the value of a gauge. The old name was `gauge`. Write `Core\Metrics::setGauge(...)` where you wrote `Core\Metrics::gauge(...)`.
- `Core\Task::runAfterResponse` runs a function after the response is sent. The old name was `afterResponse`. Write `Core\Task::runAfterResponse(...)` where you wrote `Core\Task::afterResponse(...)`.
- `Core\Router\Match` reads the values of a route with `parameters()` and `parameter($name)`. The old names were `params` and `param`. Write `$match->parameter('id')` where you wrote `$match->param('id')`.
- `Core\Script::arguments()` returns the value a script was started with. The option of a spawned script's `with()` is now `arguments:` too. The old name was `args` in both places. Write `Core\Script::arguments()` and `with(arguments: ...)` where you wrote `Core\Script::args()` and `with(args: ...)`.
- The `Core\Cli` methods that prompt or draw now say so: `askSecret`, `showLive`, `showProgress` and `selectMany`. The old names were `secret`, `live`, `progress` and `multiSelect`. Write `Core\Cli::askSecret(...)` where you wrote `Core\Cli::secret(...)`, and the same for the other three methods.
- `Core\Test::answerCli` sets the input that each prompt reads in a test. `Core\Test\Outcome->hasPassed()` checks whether a test passed. The old names were `scriptAnswers` and `passed`. Write `Core\Test::answerCli([...])` where you wrote `Core\Test::scriptAnswers([...])`, and `$outcome->hasPassed()` where you wrote `$outcome->passed()`.
- Every `Core\Xml\Writer` method that writes a part of the document now starts with `write`. For example, `writeText` writes text and `writeAttribute` writes an attribute. The old names were `content`, `attribute`, `comment`, `cdata`, `instruction` and `doctype`. Write `$writer->writeText('...')` where you wrote `$writer->content('...')`, and add `write` to the other five method names.
- `Core\IO` writes the word "directory" in full: `createTemporaryDirectory`, `makeDirectory`, `removeDirectory` and `isDirectory`. `Core\IO::metadata` returns the `Core\IO\Metadata` of a file. The old names were `temporaryDir`, `makeDir`, `removeDir`, `isDir` and `stat`. Write `Core\IO::makeDirectory($path)` where you wrote `Core\IO::makeDir($path)`, and `Core\IO::metadata($path)` where you wrote `Core\IO::stat($path)`.
- `Core\Path::parent` returns the folder of a path, and `Core\Path::fileName` returns its last part. `fromWorkingDirectory` and `thisDirectory` write their words in full. The old names were `dirname`, `basename`, `fromCwd` and `thisDir`. Write `Core\Path::parent($path)` where you wrote `Core\Path::dirname($path)`, and `Core\Path::fileName($path)` where you wrote `Core\Path::basename($path)`.
- Each `Core\BigInt` method that computes a new number is named for its result: `plus`, `minus`, `multipliedBy`, `dividedBy`, `remainder`, `raisedTo`, `raisedToModulo`, `negated`, `shiftedLeft` and `shiftedRight`. The old names were `add`, `sub`, `mul`, `div`, `mod`, `pow`, `powMod`, `neg`, `shl` and `shr`. Write `$a->plus($b)` where you wrote `$a->add($b)`, and the same for the other nine methods.
- `Core\Decimal::divideExact`, `divideRounded` and `power` write their words in full. The old names were `divExact`, `divRound` and `pow`. Write `Core\Decimal::divideRounded(...)` where you wrote `Core\Decimal::divRound(...)`, and the same for the other two.
- `Core\Math::quotient` divides two whole numbers, `divide` divides two floats, and `remainder` returns what is left after a division. The old names were `intDiv`, `fdiv` and `mod`. Write `Core\Math::quotient($a, $b)` where you wrote `Core\Math::intDiv($a, $b)`, and the same for the other two.
- `Core\Arr::difference` and `Core\Arr::intersection` compare two arrays. `Core\Arr::groupCounts` counts the elements of each group. The old names were `diff`, `intersect` and `countBy`. Write `Core\Arr::difference($a, $b)` where you wrote `Core\Arr::diff($a, $b)`, and the same for the other two.
- `Core\ObjectSet->intersection()` and `difference()` return a new set. The old names were `intersect` and `diff`. Write `$a->intersection($b)` where you wrote `$a->intersect($b)`, and `$a->difference($b)` where you wrote `$a->diff($b)`.
- `Core\Uri->resolved()` and `signed()` return a new address and leave the original unchanged. The old names were `resolve` and `sign`. Write `$base->resolved($link)` where you wrote `$base->resolve($link)`, and `$uri->signed(...)` where you wrote `$uri->sign(...)`.
- `Core\Time\DateTime->nanoseconds()` and `Core\Time\TimeOfDay->nanoseconds()` return the part of the second in nanoseconds. The option of `with()` is `nanoseconds` too. The old name was `nanos` in both places. Write `$time->nanoseconds()` and `with(nanoseconds: ...)` where you wrote `$time->nanos()` and `with(nanos: ...)`.
- `queryEach` and `queryEachAs` run a query and read its rows one at a time. `runTransaction` runs a function in a transaction, and `Core\Db\Column->isNullable()` checks a column. The old names were `stream`, `streamAs`, `transaction` and `nullable`. Write `$db->queryEach(...)` where you wrote `$db->stream(...)`, and `$db->runTransaction(...)` where you wrote `$db->transaction(...)`.
- `Core\Http\Client::openStream` opens a streamed request, and `Core\Http\TlsInfo->isVerified()` checks the certificate. The old names were `stream` and `verified`. Write `Core\Http\Client::openStream(...)` where you wrote `Core\Http\Client::stream(...)`, and `$tls->isVerified()` where you wrote `$tls->verified()`.
- `Core\Ldap\Connection->hasValue()` checks whether an entry has a value, and `searchChanges()` reads the entries that changed. `Core\Ldap\Filter::approximately` builds an approximate match. The old names were `compare`, `changes` and `approx`. Write `$ldap->hasValue(...)` where you wrote `$ldap->compare(...)`, and the same for the other two.
- Every `Core\Ldap\Ad\AccountFlags` method that checks a flag now starts with `is`, `has`, `allows` or `uses`, for example `isDisabled()` and `hasNonExpiringPassword()`. The field `trustedToAuthForDelegation` of `with()` is now `trustedToAuthenticateForDelegation`. Write `$flags->isDisabled()` where you wrote `$flags->disabled()`. The page of `Core\Ldap\Ad\AccountFlags` lists every new name.
- Every `Core\Ldap\Ad\GroupType` method that checks a flag now starts with `is`, for example `isGlobal()` and `isSecurityGroup()`. The old names were `system`, `global`, `domainLocal`, `universal`, `appBasic`, `appQuery` and `security`. Write `$type->isGlobal()` where you wrote `$type->global()`, and the same for the other six methods.
- `Core\RateLimit::consumeLocally` counts a request in the memory of this server process. `Core\RateLimit\Decision->isAllowed()` checks the result. The old names were `shed` and `allowed`. Write `Core\RateLimit::consumeLocally(...)` where you wrote `Core\RateLimit::shed(...)`, and `$decision->isAllowed()` where you wrote `$decision->allowed()`.
- `Core\WebPush\Sent->isGone()` checks whether the browser removed the subscription. The old name was `gone`. Write `$sent->isGone()` where you wrote `$sent->gone()`.
- The option `cwd` of `Core\Process::run` and `Core\Process::spawn` is now `workingDirectory`. The option `args` of `Core\Queue::push` is now `arguments`. Write `{ workingDirectory: '...' }` where you wrote `{ cwd: '...' }`, and `{ arguments: [...] }` where you wrote `{ args: [...] }`.
- Each `Novis\Image\Image` method that returns a new image is named for it, for example `resized()`, `blurred()` and `withText()`. `keepingMetadata()` replaces `metadata({ keep: true })`, and `encodeVariants()` replaces `variants()`. `Image::compare` returns a `Comparison` with the property `differenceImage`, which was `Diff` with `diff`. Write `$image->resized(width: 800)` where you wrote `$image->resize(width: 800)`. The page of `Novis\Image\Image` lists every new name.
- Each `Novis\Pdf\Document` method that returns a new document now starts with `with`, for example `withHeader()` and `withPassword()`. `created()` is now `withCreationTime()`. Write `$document->withHeader(...)` where you wrote `$document->header(...)`, and add `with` to the other method names.
- Each `Novis\Spreadsheet\Sheet` and `Workbook` method that adds to the file says what it adds, for example `addRow()`, `addChart()` and `addSheet()`. `setPrintOptions()` replaces `print()`. `Chart->withSeries()` and `combinedWith()` return a new chart. Write `$sheet->addRow([...])` where you wrote `$sheet->add([...])`. The pages of `Sheet`, `Workbook` and `Chart` list every new name.
- `Core\Str::startsWith`, `Core\Str::endsWith` and `Core\Str::replaceAll` find a match only where it does not split a character. So `Core\Str::startsWith("e\u{301}", "e")` is `false`, because the accent belongs to the `e`. The pair `"\r\n"` is one character, so `"\r"` alone does not match inside it. To change Windows line ends with `Core\Str::replaceAll`, put the pair first: `["\r\n" => "\n", "\r" => ""]`. To check whether a line ends with a line break, check for `"\r\n"` and for `"\n"`.
- `Core\Str::trim`, `Core\Str::trimStart` and `Core\Str::trimEnd` remove whole characters. A character at the end is removed only when the `characters` option has every code point of it. So `Core\Str::trim("e\u{301}", { characters: "\u{301}" })` returns the text unchanged, because the accent belongs to the `e`. To remove a letter with its accent, put every code point of it in `characters`, such as `"e\u{301}"`.
- Code in a package (a library your program installs) may change only `[limits]` settings. If code in a package writes another setting name in a call to `Core\Config::set` or `Core\Config::restore`, the call gives the error `E0667`. Remove the call. In a package, it cannot change anything.
- `Instant::toIso` writes a year before year 1 with four digits, such as `-9999-01-02T01:59:59Z`. `Instant::fromIso` reads this text back. JSON reads an `Instant` with the same rules as `Instant::fromIso`. Read a year before year 1 as four digits after the `-`.
- `toEpochSeconds`, `toEpochMillis` and `toEpochMicros` return the time since 1 January 1970, rounded down to the earlier whole unit. For example, the instant half a second before 1970 gives `-1` seconds. `Instant::fromEpoch` with the result and the remaining part gives the same instant. Before 1970, add one to the result when the instant has a part of a unit left.
- `Instant::fromIso` reads an upper-case `T` and `Z`, a `.` before the fraction, and an offset with a colon, such as `+02:00`. A lower-case `t` or `z`, a comma, the second `60` or an offset like `+0100` throws a `ParseError`. So does a year that does not have four digits, such as `-009999`. Write `T`, `Z`, a `.` before the fraction, and an offset with a colon, such as `+01:00`.
- `Date::fromIso('-0000-01-01')` throws a `ParseError`. Year 0 is written `0000`. Write year 0 as `0000`.
- The parameters of `Date::at` are named `year`, `month` and `day`. Write `Date::at(year: 2024, month: 12, day: 24)`.
- `Core\Arr::append` uses the same key as `$a[] = $v`. After `unset` removes the largest number key, the next value gets the key after the removed one. To number the keys again from `0`, call `Core\Arr::values` first.

### New

- The [debug viewer](https://novis-lang.org/tools/debug-viewer/#debug-a-server) on your computer can show the records of a server, such as a production server. `[debug.remote]` lists the public key of each developer who may connect, and `nvs debug key` prints your key. A connection without a listed key ends before the server reads a request.
- The [debug viewer](https://novis-lang.org/tools/debug-viewer/) has three new pages. **Outbound** lists the calls your code made to other servers, and **Code** shows which lines ran and which lines copied a value, over all requests. **Schedule** shows each `[[schedule]]` job with its next run, and each queue with its pending, failed and dead-letter jobs.
- A production server records no dumped value, only its file and line and the type and size of each value. In development, a recorded JSON or form field named `password`, `secret`, `token` or `api_key` is replaced with `[redacted]`. The **Settings** page of the debug viewer lists the newest 50 sign-ins.
- A failed TLS connection names its cause, who can fix it and how, as [TLS connection errors](https://novis-lang.org/guides/how-to-use/tls-connections/) explains. For an expired certificate, the message gives the date it expired and the time on this host's clock. For a wrong pin, it gives the `sha256//` hash of the server's public key.
- `Core\Mail\Message::parse` reads Outlook `.msg` and `.oft` files into the same message an `.eml` file gives. A `winmail.dat` attachment is replaced by the files and the body inside it. A signed message with its content inside a `smime.p7m` file is opened, and a uuencoded file in the text is an attachment.
- `Core\Html::attributes` writes a map of attributes into a tag, such as `<input<?= Core\Html::attributes(['value' => $name, 'disabled' => true]) ?>>`. Every value is escaped and quoted, `true` writes the name alone, and `false` and `null` leave the attribute out. A URL attribute such as `href` is left out when its URL starts with `javascript:`.
- The debug viewer has a Debug page that lists every `Core\Debug::dump` value and every profile, newest first. You can filter the list, and its By site tab groups the dumps by the line that made them. The Stream page, which lists every record, also shows the value of each dump.
- `Core\FileTransfer::open` connects to a file server over SFTP, FTPS or FTP, with the server and the sign-in of a `[file_transfer.<name>]` block in `nvs.toml`. A program gives only the name of the block. The same code works with a `directory` block, which is a folder on disk that replaces the server in tests.
- A `[file_transfer.<name>]` block names a server, and `[capabilities.file_transfer] connect` lists the blocks a program may open. An `sftp` block needs the server's host key in `host_key` or `known_hosts_file`. An `ftp` block allows only an `anonymous` sign-in, so a password is never sent unencrypted.
- `nvs config host-key <host>` connects to an SFTP server and prints the fingerprint of each of its host keys. It also prints the `host_key` line for a `[file_transfer.<name>]` block. Compare each fingerprint with the one your provider publishes before you use it.
- A rename can move a class to another namespace. Write its full new name, such as `Shop\Billing\Cart`. Every `use` line changes, and the file moves to the folder that `autoload` reads for the new name.
- `Core\Mail\Message::parse` reads a raw email, such as an `.eml` file or the body of a webhook. It returns the headers, the text and HTML bodies and the attachments, and a broken message does not throw an error. Every value is tainted: it comes from outside your program, so you must check or escape it.
- `Core\Imap` reads a mailbox over IMAP (the protocol a program uses to read a mailbox on a server). A program opens an `[imap.<name>]` block of `nvs.toml` by its name, and then searches, fetches, moves, flags and deletes messages. For tests, a `directory` block reads a folder of `.eml` files instead of a server.
- A request's page in the debug viewer shows its handler, its memory peak and limit, its response size, and the stack of an exception. Each cache, HTTP, file and process event shows its result. Sent mail and jobs pushed to a queue are events too.
- The debug viewer has a new design, with a dark and a light theme. The request list has filters, summary tiles and the time split of each request, and a request page has tabs. Two new pages show totals for each route and for each query.
- A button in VS Code opens the debug viewer in an editor tab or in your browser. The setting `nvs.debugViewer.openIn` chooses the tab or the browser. In the tab, a click on a `file:line` opens that file in the editor.
- `[[debug.server]]` lists the servers that the debug viewer on a developer's computer connects to. Run `nvs debug fingerprint` on a server, and add the line it prints to that server's entry. This line identifies the server's certificate, and the viewer connects only to a server that has this certificate.
- `[debug.remote] listen` is the address where developers connect to a server's debug records. The viewer sends the protocol name `nvs-debug/1` when a connection starts. A proxy on port 443 can read this name and send the connection to `listen`.
- `Core\Debug::recordIfArmed` records the request only while a developer has started a capture for its point in the debug viewer. A capture records requests for a short time, and then ends on its own.
- A running server reads a changed `[debug.remote]` block without a restart. When you remove a key, the open connections with that key end. `[debug.remote] listen` and `[[debug.server]]` need a restart of `nvs debug`.
- The **Debug** page of the debug viewer lists traces beside dumps and profiles. Each profile and trace shows the file and line that started it, and **By site** groups every kind by its line. The number beside **Debug** counts every record since you opened the viewer.
- The debug viewer shows the server's own log lines, such as its start, a reload or a compile error, on the **Logs** page. The **Server** filter shows only these lines. You do not need `nvs debug --tail` for them.
- When a request does not pass one of the server's checks, the debug viewer shows the cause. An example is a body that is too large. The **Refused** filter of the request list and the search term `refused:<cause>` find these requests.
- A run's page in the debug viewer has a **Tests** tab with each test of `nvs test` and its result. Its **Output** tab shows what the run printed. It also lists the run's profiles, and has a **Coverage** tab.
- The debug viewer's timeline shows calls to LDAP, IMAP, file transfer servers and Redis, database transactions and schema applies. Each call shows the server it reached, and a failed call shows its error's class. Search finds a call with `kind:` and `target:`.
- A request that opened a WebSocket or an event stream shows the connection in the debug viewer. You see how long it was open, the frames each way and why it closed. In development, the first 32 frames each way are shown.
- The **Errors** page of the debug viewer has a **Faults** tab. It lists each request or run that a panic or a limit stopped, and each TLS connection that failed, with its cause and its message.
- With `[debug] store = true`, each profile and trace is recorded with the file and line that started it. The **Debug** page of the [debug viewer](https://novis-lang.org/tools/debug-viewer/#debug-calls) lists them.
- With `[debug] store = true`, `nvs test` records the result, the duration and the failure message of each test. `nvs test` and `nvs run` keep the last 64 KB they printed in development. The debug viewer shows both on the run's page.
- When a browser opens the `http://` address of the debug viewer (`nvs debug`), the viewer returns a short text that says to open the `https://` address. When a browser does not trust its certificate, the viewer writes a line that names `[debug] tls_cert_file`. At start, it warns about a certificate that has expired, expires within 14 days or is not for its address.
- When a client starts a TLS connection on a plain HTTP port, the server answers `400` and logs a warning. The warning names the address and port, and says to set the proxy, such as nginx, to connect to Novis with `http://`. The server logs at most one such warning a minute for each address and port.
- `Core\Html::mergeAttributes` merges sets of attributes into one map. For each name, the value of the later set is used. `class` and `style` are joined, so a component can add its own classes to the classes of its caller.
- `Core\Html::sanitize` keeps a link that starts with `tel:`. On a phone, such a link opens the dialer with the number.
- `Core\Markdown::toHtml` keeps a link that starts with `tel:`. On a phone, such a link opens the dialer with the number.
- `Core\FileTransfer\Connection` lists, reads, writes, moves and removes files on the server, with the method names of `Core\IO`. `write` first writes a temporary `.part` file and then renames it, so the server never has half a file. `readStream` reads a file in chunks of at most 64 KiB, so a large file is never in memory at once.
- `list` and `walk` return one `Core\FileTransfer\Entry` for each file or folder, and it has the same methods as `Core\IO\Entry`. Its `size`, `modifiedAt` and `permissions` methods return `null` when the server does not send the value. Every string it returns is tainted: the server chose it, so the methods of the connection do not accept it until your program checks it.
- `Core\Db::open` has the TLS settings of `Core\Http\Client`: `tlsCa`, `tlsPin`, `tlsVerifyHost`, `tlsVerify` and `tlsMinVersion`. A setting that makes the certificate check less strict needs the host in a list under `[capabilities.tls]`, or the call throws a `LogicError`. A `[db.<name>]` block has the keys `tls_ca_file`, `tls_pin`, `tls_verify_host`, `tls_verify` and `tls_min_version` for the same settings.
- `Core\Ldap::open` has the TLS settings of `Core\Http\Client`: `tlsCa`, `tlsPin`, `tlsVerifyHost`, `tlsVerify` and `tlsMinVersion`. A setting that makes the certificate check less strict needs the host in a list under `[capabilities.tls]`, or the call throws a `LogicError`. The `[ldap.<name>]`, `[mail.<name>]`, `[imap.<name>]` and `[cache.shared]` blocks have the same keys as a `[db.<name>]` block, such as `tls_verify`.
- `Core\Path::matches($pattern, $path)` checks whether a path matches a pattern such as `*.jpg` or `src/**/*.nvs`. The syntax is the same on every system, and the comparison is case-sensitive. It has `*`, `?`, `**`, sets in brackets such as `[a-z]` and choices in braces such as `{jpg,png}`.
- `Core\IO::walk` gives a `Core\IO\Entry` for each file and folder. `path()`, `relativePath()` and `name()` give the full path, the path from the start folder and the last part. `isFile()`, `isDirectory()` and `isLink()` tell you what the entry is.
- `Core\IO::walk` reads one folder at a time while the `foreach` loop runs, and gives a `Core\IO\Entry` for each file and folder. The order is the same on every system: a folder, then everything inside it, with names sorted. The option `{ skip: ['node_modules', '.git'] }` leaves out matching entries, and `walk` does not read a matching folder.
- `Core\IO::list` sorts the names by their bytes, so the order is the same on every system. It leaves out every file and folder the program may not read, and `Core\IO::walk` does the same in every folder. So server work does not see `.env`, `.git` or `nvs.toml` unless `nvs.toml` grants them, for example with `read = ["."]`.
- `Core\IO::lines` reads one line per step of the `foreach` loop, so a file larger than the memory limit can be read. A line that is not valid UTF-8 throws an error inside the loop, at that line. A second loop goes on where the first loop stopped.
- A method that returns `static` may also return a variable inside `if ($o is static)`, or a variable declared with `static` in its type. Each value written to such a variable must be an object of the class the call names. Any other value is the error `E1022`.
- `[opcache] incremental` keeps two things in memory after a compile: the result of checking each file for errors, and the code of each function. A reload after an edit then checks only the files that changed. The default is `true` in development and `false` in production.
- A reload compiles only the functions that changed, and uses the saved code of every other function. The `program reloaded` line in the log counts the files checked and the functions compiled and reused.
- The compile cache has one entry for each source file, with the code of each function in it. After an edit inside one function, only that function is compiled again.
- `nvs cache gc` first deletes the entries that no compiled program uses, such as the code of a file you edited. Then it deletes the oldest entries if the cache is larger than its limit.
- `Rendered->dropped` lists each name in `font-family` that has no font, such as a typo. The property is `font-family`, and the value is the name. So a test that checks that `dropped` is empty also finds a misspelt font.
- `#[TestOnly]` marks a class, interface, enum or method that is only for tests. Only test code can use it, and the editor offers it only there. `nvs run` and `nvs build` leave it out of your program.
- `Rendered->pages` has one `Page` for each page of a rendered PDF file. You can read the page of each `data-mark` after one render. `new Rendered` takes the pages as its third value.
- When you write an anonymous object directly where a shape is needed, it may have only the fields of that shape. Another field is the error `E0454`, and the message suggests the field you probably meant. So `{ frezee: true }` for `{ freeze?: bool }` no longer compiles.
- Class name completion suggests only the `Core` classes and the classes in the folders that your program's `autoload` lines name. In a file that no program loads, it suggests every class.
- The warning `W1039` shows a string that a property method compares with the property name, when the class has no property with that name. Such a typo would only fail when the program runs.
- When you move a class file to another folder with `nvs code move` or in the editor, the class gets the name that its new path gives. `nvs code rename --from <file>` does a list of renames in one change.
- Every rename and move is checked before it changes a file. If the new code would not compile, nothing changes, and you see the error.
- `nvs code unused` prints every declaration that nothing in the project uses, and `nvs code delete` deletes one. `nvs code extract`, `implement`, `inline` and `signature` do from a terminal what the editor's actions do.
- The editor greys out a declaration that nothing uses, and **Delete unused** deletes it. **Inline variable**, **Inline this call** and **Inline method** replace a variable or a call with its value.
- Three new editor actions ask you for text first. They change the parameters of a method, move a member to another class, and extract an interface. `nvs code signature`, `nvs code move` and `nvs code extract interface` do the same.
- `Core\Mail\Message::kind` returns what kind of message it is: a bounce, a delay, a complaint, an automatic reply, a reply or other. A bounce is a message from a mail server that says your mail could not be delivered. `answers()` returns the message id of the mail it is about, so you can find the mail you sent.
- `Core\Mail\Message::report` reads the delivery report in a bounce or a delay. For each recipient, it gives the address, what happened, the status code such as `5.1.1`, and whether the failure is permanent.
- `Core\Mail::send` returns the `Message-ID` it wrote. New options add display names, attachments, thread headers, a one-click unsubscribe link and a bounce tag.
- The CSS of an HTML mail is copied into the `style` attribute of each element it matches, because most mail programs ignore a `<style>` element. `@media` rules and rules with `:hover` stay in `<style>`. A `<link rel="stylesheet">` throws an error.
- A `[mail.<name>]` block can use TLS from the first byte, a private CA, `AUTH LOGIN` and `XOAUTH2`. The `dkim_*` settings sign every message, and `capture = true` keeps each message and sends nothing.
- `Core\Mail::preview` builds a mail body as `send` would and sends nothing. It returns the HTML with its CSS inlined, the plain text, and the CSS rules that stayed in `<style>`.
- `Core\Mail\Attachment` adds a file to a mail, from a path or from bytes. An inline image's `src()` is the `cid:` URL to write in an `<img>` element.
- `Core\Mail\Address::of` is an email address with a display name, such as `"Ada Lovelace" <ada@example.com>`. A plain string is always an address alone.
- `Core\Test\SentMail` reads every part of a sent message: its `Message-ID`, the sender's name, the attachments, the thread headers, the unsubscribe link and the bounce tag.
- `Core\Test\SentMail::html` returns the HTML as sent, with its CSS inlined. `text` returns the plain text as sent, which Novis makes from the HTML when the program gives none.
- The debug viewer has a Mail page. It lists the messages a `capture = true` block kept. A message shows its HTML in a safe frame, its plain text, its headers, its attachments and which CSS rules stayed.
- The debug viewer has a Runs page. It lists scheduled jobs, queue jobs and runs of `nvs run` and `nvs test`, each with its outcome, memory, queries and dumps. A run's page has the tabs of a request's page, except Request, Response and Coverage.
- `[debug] inline` adds the output of `Core\Debug::dump` to an HTML page. With `[debug] store` on, this output also shows how many queries the request ran. It has a link that opens the request in the debug viewer.
- `nvs debug link` prints the link to the debug viewer and starts nothing. With `--json`, it also prints the link an editor shows and whether `nvs debug` runs.
- Three code lenses show what recorded requests did. Above a route handler, a lens shows the requests and their p50 duration, and above a `Core\Debug::dump` call, the newest value. Above a `throw`, it shows how often it was thrown and when it was thrown last.
- `array<Status, string>` is an array whose keys are the cases of the enum `Status`. Any other key does not compile, and a `foreach` key and `Core\Arr::keys` give the keys back as cases. `$data as array<Status, string>` checks each key of an array read from JSON.
- At a `match` arm, a key of an `array<Status, T>` and an argument of an enum type, completion lists the enum's cases first. At an arm and at a key, it lists only the cases you have not written yet. A quick fix adds the arms that a `match` is missing.
- A `match` over an enum must handle every case. If it has no `default` arm and a case has no arm, the program does not compile (`E1016`). The error names each missing case, and the editor can add the missing arms.
- A class constant and a property default can contain enum cases, `Priority::High as int`, `Foo::class` and other class constants, also inside an array. So `const array<Priority, string> LABELS = [Priority::Low => 'low']` is a table that the compiler builds once.
- A method parameter of type `callable(static): bool` takes a function for the class the call names. `Order::check(fn (Order $o): bool => ...)` compiles, because the call names `Order`. Inside the method, the compiler checks `$rule($this)` and `$rule(new static())`, and any other argument to `$rule` is the error `E1015`.
- `extend Core\Time\Date as BusinessDays { … }` adds methods, constants and properties to a class, an interface or an enum from `Core` or from another package. A file that writes `use` for the block can call the added methods. A call of an added method costs the same as a call of a static method.
- An enum body can declare methods and constants. In a method, `$this` is the case. A static method and a constant are called on the enum, such as `Suit::count()`.
- In a class, completion lists the methods of the parent classes that you can override. When you choose one, the editor writes the whole method. Its body calls `parent::name(...)` with the same parameters.
- A `#[Core\Query]` parameter declared `?T $x = null` is optional, and its value is `null` when the key is missing. A `bool` query value is written `1` or `0`, and any other text gives the status `400`. A capture or a query value can be a `Core\Time\Date`, `TimeOfDay` or `Instant`, and a query value can also be a `DateTime`.
- `Core\Router::url` and `Core\Uri::buildQuery` write a `Core\Time` value as its ISO text, and a `Parses` object as the text of its `format` method. `Core\Router::url` leaves out a query key whose value is `null`. A value in the `$params` array whose type the parameter cannot take, such as a `Date` for a `uint`, does not compile.
- A class that implements `Parses` must now also declare `format()`. It returns the text that `parse` reads, and `Core\Router::url` uses it to write a link.
- `Core\Uuid::format` and `Core\Queue\Id::format` return the text that `parse` reads. It is the same text as `toString`.
- In a `final` class, `static` means that class. So a method that returns `static` may return any object of the class, such as a record that `parse` loads from a database.
- Inside `Core\Router::dispatch`, `Core\Router\Match::parameter` and `parameters` also return each converted `#[Core\Query]` value. So `Gate::allows` can check a record that a query value loaded.
- A `Core\Time\Date`, `TimeOfDay`, `DateTime`, `Duration`, `Zone` or `Core\Uuid` is now a JSON string, as `Instant` already was. A time zone is written as its name, such as `"Europe/Vienna"`. A text that is not valid throws a `ParseError` that names its key.
- The API document lists an optional query value as not required. A `bool` query value is the integer `0` or `1`. A `Date` has the format `date`, and an `Instant` has the format `date-time`.
- A command's argument or option can be a `Core\Time\Date`, `TimeOfDay`, `Instant` or `DateTime`. The user writes it as its ISO text. A text that is not valid is a usage error.
- `==` and `!=` now compare a `Date`, `TimeOfDay`, `Instant`, `Duration`, `Zone` or `DateTime` by its value, so `90m == 1h30m` is `true`. Two `DateTime` values are equal when they name the same moment, even in different time zones. Objects of every other class are still equal only when they are the same object.
- `Core\Time\DateTime::compareTo` returns `-1`, `0` or `1`, by the moment of each value. So `<`, `<=`, `>` and `>=` now work on two `DateTime` values, also in different time zones.
- `Core\ObjectMap` and `Core\ObjectSet` find a key with `==`. An equal `Core\Time` value is the same key, so `Date::at(2026, 3, 9)` finds the entry of another `Date` for that day. Objects of your own classes are still found only by identity.
- `Core\Time\DateTime::fromIso` reads a text with an offset and a time zone name, such as `2026-01-05T08:30:00+01:00[Europe/Vienna]`. For such a text, the `$zone` argument is optional. An offset that the zone does not have at that time throws a `ParseError`.
- `toIso()` writes a `Date`, `TimeOfDay` or `DateTime` as ISO 8601 text, such as `2026-01-05` or `08:30:00`. A `DateTime` also writes its offset and time zone: `2026-01-05T08:30:00+01:00[Europe/Vienna]`. `fromIso` reads each text back to an equal value.
- `Core\Time\Date::startOf` and `endOf` return the first or last day of the date's week, month, quarter or year. `difference` counts whole days, weeks, months, quarters or years between two dates. `next` and `previous` find the nearest date on a given weekday.
- A `Date` and a `DateTime` return four more calendar parts. `daysInMonth()` is the number of days in the month, and `quarter()` is `1` to `4`. `isoWeek()` and `isoWeekYear()` are the week number and its year in ISO 8601, where a week starts on Monday.
- `Core\Time\Date::parse` reads a date with a pattern, such as `dd.MM.yyyy`. `Core\Time\Date::range` returns every date from one date to another, both included. Its `step` option can be a day, week, month, quarter or year.
- `Core\Time\Duration::toClock` writes a duration as hours and minutes, such as `25:30` or `-1:15`. With `seconds: true` it also writes the seconds. `Core\Time\Duration::fromClock` reads such a text back to a `Duration`.
- `Novis\Intl\DateFormat::Fields` selects which parts of a date are shown, such as only the month and the year. The locale decides their order, so `YearMonth` shows `Januar 2026` in `de`.
- `Novis\Intl\DateFormat::dates` and `Novis\Intl\DateFormat::dateTimes` take a `fields` option, a case of `DateFormat::Fields`. On `dateTimes`, the cases without a day throw a `LogicError`. Use `dates` to show only a month or a year.
- `Core\Reflect\PropertyInfo::isLateInit` returns `true` for a property declared `lateinit`. `Core\Reflect\PropertyInfo::isReadonly` returns `true` for a property declared `readonly`. Both also work for a property that the class inherits.
- The server now builds the description of each class once, when it loads your program. `Core\Reflect::forClass`, `Core\Reflect::forObject` and `Core\Reflect\EnumInfo::of` return that description, so two calls for the same class return the same object. A list such as `properties()` or `methods()` is built once per request.
- `nvs meta --json` writes `readonly` and `lateinit` in the signature of a property, before the type. An example is `lateinit ?Customer $buyer`.
- `@see` in a doc comment can name a file in your project, and one heading of a Markdown file: `@see notes/refunds.md#who-can-get-a-refund`. The compiler checks that the file and the heading exist, and a path outside the project folder does not compile. The page that `nvs doc` writes links to the file.
- In a doc comment, go to definition, hover, completion, find references and rename work on each `@see` target, `@example` path and `@throws` class. When you move a file or a folder, each `@see` and `@example` path to it changes. If a `@see` heading is not in the file, the quick fix changes it to the most similar heading.
- `Core\Str::afterPrefix` checks that a string starts with a prefix and returns the rest of the string. `Core\Str::beforeSuffix` does the same at the end. Both return `null` when the string does not match.
- The warning `W1036` shows a `Core\Str::slice` that cuts off a prefix or a suffix after `Core\Str::startsWith` or `Core\Str::endsWith` tested it. It names `Core\Str::afterPrefix` or `Core\Str::beforeSuffix`, which do both in one call. When the cut is the first line inside the `if`, the editor offers a fix that writes the call for you.
- You can pass `Foo::class` where a `class<T>` is expected. You do not need to write `as class<T>`. A class name in a string variable still needs `as`.
- The page of each setting says whether a request may change it with `Core\Config::set`. A page for a block lists the settings in it that a request may change.
- Inside the name you pass to `Core\Config::set` or `Core\Config::restore`, the editor lists the settings a request may change. The hover on a name says how a request may change that setting.
- After an edit, the editor checks fewer files. A change inside a method body or a comment checks only the file you edit. A change to a method also checks the subclasses, and for a `public` method the files that call it.
- In the VS Code Explorer, a file that declares one attribute shows the letter `A`. Its tooltip is "This file declares an attribute."
- Inside `#[Name(`, the editor shows the fields of the attribute declaration as signature help. Each field shows its doc comment.
- An attribute that nothing declares has the quick fix **Declare the attribute**. It writes an `attribute` declaration in the same file, with a field for each key you wrote.
- The editor colours the words `class`, `method`, `property` and `parameter` after `on` in an attribute declaration. Each field name has the colour of a property name.
- The outline lists each attribute declaration and its fields. The body of an attribute declaration folds.
- The editor completes `attribute` and `repeatable` at file level and in a class or interface body. It also completes the type of each field in an attribute declaration.
- Go to definition, find references, highlight and rename work on the fields of an attribute declaration. They also work on each key in a `#[Name(key: …)]` use.
- `nvs code order` moves an attribute declaration in a class to the top of the class, with the `enum` and `type` declarations. **Order class members** in the editor does the same.
- `Core\Csrf::token` saves no session data for a new visitor. The response still sends the session cookie, and the server accepts the token on the next request. The server saves session data only when the program writes a value with `Core\Session`.
- `Core\Bytes::at` takes `tainted bytes` and returns a plain `uint`. `Core\Bytes::join` takes an `array<tainted bytes>`, and the result is then `tainted bytes`.
- Text from a `Core` method is `tainted` unless the method says where the text comes from. A `tainted` value passed to a parameter that does not accept `tainted` text does not compile. The error names the method that makes the value safe for that parameter.
- `Zone::of` gives the zone the name the time-zone database uses. `Zone::of('europe/berlin')` gives the zone `Europe/Berlin`.

### Faster

- A `[mail.<name>]` block keeps its connection open for the next message, so a second message does not need a new TLS connection or sign-in. `pool = false` opens one connection per message.

### Fixes

- The VS Code extension restarts the language server when you rebuild `nvs`, change the setting `nvs.path` or run **Novis: Restart Language Server**. It stops the old server first, and then it starts the new one. While the new server starts, the Novis item in the status bar shows `starting`.
- `$o is static` checks the class the call names when the program runs. In a base class `Model`, called as `Order::findAll()`, it is `true` for an `Order` and `false` for a `Customer`. Inside an anonymous function, `is static` does not compile.
- When you rename a property, the name that `initProperty`, `onPropertyGet`, `onPropertySet` and `beforePropertySet` compare as a string changes too. Find references lists that string.
- `[debug] index_age` and `[debug] index_max` delete the records of a finished run one at a time, oldest first. Before, all the records of a finished run were deleted at the same time. The page of a run in the debug viewer says the time before which its records were deleted.
- `[debug] index_max` now limits every record in the debug database, oldest first, including the records of a command that is still running. Before, the records of a running command were not deleted for size. The records of every finished request were deleted instead.
- A route parameter of type `Core\Queue\Id` now gets the id from the link. Before, every request to such a route gave the status `500`.
- A `#[Core\Json\Derive]` class with a property of a `Core` class that has no JSON form, such as `Core\Uri`, stopped the program with an internal error. It is now the compile error `E0756` at that property. Declare such a property `string`, and convert the text after the decode.
- `nvs agent show` prints the help of a built-in name. For an enum of `Novis\Image`, `Novis\Intl`, `Novis\Pdf` or `Novis\Spreadsheet`, it now also lists the enum's cases.
- When a request calls `Core\Response::sendFile` more than once, each call replaces the earlier file. The request sends only the last file. The `max_output` limit in `nvs.toml` now counts only that file.
- When the memory limit stops a `set`, `add` or `push`, the revocable object is not added, and a later `revoke()` works as usual. `Core\Debug::dump` does not print a `#revocable` line.
- `nvs reload` exits with `1` when a server does not reply. Its line says `could not be reached` or `closed the connection without a reply`. A server that is shutting down prints a line that says it is stopping.
- A request to the test server uses the test's clock and its `env:` variables. What the request logs or sends as mail is in `Core\Test::logs` and `Core\Test::sentMail`.
- A double can replace an interface method that has a body with a function. The double then runs that function.
- `nvs test --since` also runs the tests that reach a deleted or renamed file or method. When it cannot tell which tests a change affects, it runs every test.
- A `Core\Arr` function that takes a key, such as `hasKey`, gave a compile error for a `uint` key (an unsigned whole number). It now takes a `uint` key, as `$a[$key]` already did. So `Core\Arr::fillKeys($ids, true)` works when `$ids` is a list of `uint` values.

### Internal changes

896 further commits: docs (631), chore (148), test (93), wip (14), build (5), refactor (5).

### Details

#### Breaking changes

What a break may and may not be is `rule:packaging/the-versioned-surface-is-enumerated`, `rule:packaging/below-1-0-the-breaking-slot-moves-left` and `rule:packaging/who-can-see-it-decides-the-release-slot`.

- **config**: the outbound TLS block is [tls.client] ([`59806658`](https://github.com/novis-lang/novis/commit/598066583e6e0585b05e4e891c83957facdb75d1))
- **mail**: a body is a string or Core\Html\Markup, and a message carries attachments and inline images ([`1932603b`](https://github.com/novis-lang/novis/commit/1932603b0d968b937c785b507a6201260a1eb45c))
- **packages**: Image, Pdf and Spreadsheet members say whether they copy or add ([`e2b77680`](https://github.com/novis-lang/novis/commit/e2b776808c354c62211901b3050d9ad5d0e8b7d7))
- **routing**: a Parses class writes itself with format, and a link checks the type of each value ([`dc0cdd4b`](https://github.com/novis-lang/novis/commit/dc0cdd4b5dca1a445d71455fa104fcc9b629233a))
- **stdlib**: the command line and file system members say whether they ask, show or write ([`bfe37452`](https://github.com/novis-lang/novis/commit/bfe3745231fe9370bd4a93dfb3b52bfe0af24704))
- **stdlib**: the last names the naming check listed say what they do ([`a1088717`](https://github.com/novis-lang/novis/commit/a1088717adf7066a629c618bc0a1a05043fc0228))
- **stdlib**: the request path's members say whether they send, start, set or read ([`cfaae8c3`](https://github.com/novis-lang/novis/commit/cfaae8c398197073e0e2f8c82ca83f4cc9a2f3f5))
- **stdlib**: the value and data members say whether they copy, read or run ([`33bcea42`](https://github.com/novis-lang/novis/commit/33bcea42502b158eaa070ec10c1aa9a87987b2fb))
- **syntax**: spawn script's with() takes arguments:, and args: is an unknown option ([`b01c5648`](https://github.com/novis-lang/novis/commit/b01c564884dc33a1d85a3e0461154105f70a282b))
- **types**: a moved or removed Core name is an unknown name while pre-alpha ([`a79df6fe`](https://github.com/novis-lang/novis/commit/a79df6fe7c3391536ad13d9b153d3504d7630b0e))

#### Features

- **cache**: a compile under opcache.incremental reuses each function's kept code before the disk ([`40f65d5c`](https://github.com/novis-lang/novis/commit/40f65d5c806ee282f703a8eae9a30caacffaf348))
- **cache**: a rediss:// [cache.shared] store relaxes TLS under its host grants ([`82b4c3c8`](https://github.com/novis-lang/novis/commit/82b4c3c874554906765f5aa59ec90cccc5b9fd63))
- **cache**: a reload under opcache.incremental checks only the files whose key moved ([`89d4363f`](https://github.com/novis-lang/novis/commit/89d4363f1ce0ee03b1f38aaa69838949a678aa59))
- **cache**: code is stored one entry per source file under a program list, and a cold compile emits each function once ([`d854a1d9`](https://github.com/novis-lang/novis/commit/d854a1d9f5a99c2b64856e4d6efc90dd1acdd074))
- **cli**: nvs code delete removes a declaration nothing uses, and the file of a sole type ([`cbd71535`](https://github.com/novis-lang/novis/commit/cbd71535ed60b5eec7db462ba22cfabafcacc4e3))
- **cli**: nvs code extract and implement write what the editor's actions write, and say why when they cannot ([`3c3cb597`](https://github.com/novis-lang/novis/commit/3c3cb597dd0a9e8a7cde6eb41a7f1d379eeb72a6))
- **cli**: nvs code extract interface writes an interface's file and implements it ([`52f954c8`](https://github.com/novis-lang/novis/commit/52f954c87e911a04c6863349672445d8d523b3f5))
- **cli**: nvs code inline and the editor's refactor.inline replace a local's reads or a method's calls with their code ([`b164bfa9`](https://github.com/novis-lang/novis/commit/b164bfa94a15d38fb2d5a924a1bcde2f41b41d62))
- **cli**: nvs code move Class::member Class moves a member into another class ([`3404ec8d`](https://github.com/novis-lang/novis/commit/3404ec8d50a716e0b3706a8029535afe887e0fc7))
- **cli**: nvs code rename --from applies a list of renames in one checked write ([`4f327723`](https://github.com/novis-lang/novis/commit/4f327723549b0a45546958c6a92859cc62478f0e))
- **cli**: nvs code signature changes a method's parameters in its override family and at every call ([`7f63eafb`](https://github.com/novis-lang/novis/commit/7f63eafbb73ebb84ea69daf70b7ed24db6059979))
- **cli**: nvs code unused lists what nothing uses, and routes, tests, overrides, strings and a package's API count ([`a0b4f82e`](https://github.com/novis-lang/novis/commit/a0b4f82e718eb1b79d4670c095330d8f5c0de85b))
- **cli**: nvs config host-key prints an SFTP server's host-key fingerprints and the host_key line to pin ([`c3582f8b`](https://github.com/novis-lang/novis/commit/c3582f8b40d8b32b125a3989d0eb2915fce4f46d))
- **cli**: nvs meta writes a `@see` file target from the program root, and nvs doc links it ([`21b4f43f`](https://github.com/novis-lang/novis/commit/21b4f43fc70968fb2577bd6f40a239925cce1699))
- **cli**: nvs meta writes each extend block, and nvs agent names its added members ([`72f56603`](https://github.com/novis-lang/novis/commit/72f56603a09ea1a98ccd2b9e2b46260ac7395a21))
- **codegen**: a function's program-wide numbers are bound at link time, so its bytes do not depend on its place ([`4f0fbad6`](https://github.com/novis-lang/novis/commit/4f0fbad69b6f5afcd58963eaec0142b1ad2e0929))
- **codegen**: compile_pieces compiles only the functions whose key misses, each into position-free code ([`1536514b`](https://github.com/novis-lang/novis/commit/1536514bdca1e6f7171a9923d7449f2b5308cdfb))
- **codegen**: each function has a key built from the IR its emit wrote ([`fbc55bce`](https://github.com/novis-lang/novis/commit/fbc55bce3ff7cccea493e66537125765f85b9a11))
- **config**: Core\Config::set changes only the keys SETTABLE lists ([`a0676be2`](https://github.com/novis-lang/novis/commit/a0676be2841fdb03d42d8a2af06e07fd5bf770e9))
- **config**: a [file_transfer.<name>] block names an SFTP, FTPS or FTP server, and file_transfer.connect grants it ([`96d9b681`](https://github.com/novis-lang/novis/commit/96d9b681f6723f93ca86913d3c39f38f5a35b7b4))
- **config**: an [imap.<name>] block names a mailbox, and imap.connect grants it by name ([`2f32e146`](https://github.com/novis-lang/novis/commit/2f32e146eceb66068e3d64f090a1e23bf84b91d0))
- **config**: every client block takes the TLS relaxation keys under their host grants ([`845fa3ab`](https://github.com/novis-lang/novis/commit/845fa3ab4f225377b9c63650a1d6be3adc64f8e4))
- **config**: nvs.toml reads [debug.remote] and [[debug.server]], and refuses a malformed key or fingerprint ([`81d62607`](https://github.com/novis-lang/novis/commit/81d626073debfc42343ceec2f88f631c7d7fab87))
- **config**: opcache.incremental is a System directive whose startup default the mode chooses ([`a4ce8bfd`](https://github.com/novis-lang/novis/commit/a4ce8bfd2b9df51054301c6795d92810511fae2a))
- **db**: Core\Db::open takes HTTP's five TLS options under their host grants, and Core\Db::Tls is gone ([`99eaef33`](https://github.com/novis-lang/novis/commit/99eaef332a440529a37ccbb7cf7adec99b88ef4b))
- **db**: every database target carries the block's TLS policy in place of its bundle path ([`fc4ebd32`](https://github.com/novis-lang/novis/commit/fc4ebd324a8660561cff4760c096a61b2d25c189))
- **debug**: GET /api/copies sums each copy site and GET /api/coverage/summary each file's lines over requests ([`e0b1ad28`](https://github.com/novis-lang/novis/commit/e0b1ad28f09bcbeaf3a18e4baaba44d9b3c66fa6))
- **debug**: GET /api/runs pages the runs and GET /api/run opens one, and a group lists its runs ([`ab08d140`](https://github.com/novis-lang/novis/commit/ab08d1409b10c08fa1463dea654332d9c58d3e79))
- **debug**: LDAP, IMAP and file transfer calls emit trace events with their block as the peer ([`184b3a39`](https://github.com/novis-lang/novis/commit/184b3a397d9a53af204b6e9ead6bc4828cb038ad))
- **debug**: WebSocket and event stream connections write an open and a close record with a bounded frame sample ([`60973dea`](https://github.com/novis-lang/novis/commit/60973dea61ee7a82aa17c1dc8044034ecf64440e))
- **debug**: a cache, HTTP, file and process event carries its outcome ([`aeb3754a`](https://github.com/novis-lang/novis/commit/aeb3754a149a7af3eaae4004ed80a3c932ef72e0))
- **debug**: a capture of a route or a session records its requests, and a real server's captures end at their window ([`87390b50`](https://github.com/novis-lang/novis/commit/87390b50b4af967a91fc0522855fff43fa58c1d6))
- **debug**: a developer's client offers nvs-debug/1, so a proxy on port 443 routes it to a server's debug service ([`50cc13a3`](https://github.com/novis-lang/novis/commit/50cc13a3f11455ba163a5dcf1c279b01f9723a8e))
- **debug**: a developer's nvs debug reads each listed server through its pinned fingerprint and merges a group's lists ([`cdc1ada7`](https://github.com/novis-lang/novis/commit/cdc1ada774892876233c4496d314ac07dcace204))
- **debug**: a panic, a limit hit or a failed TLS connection writes a fault event with its cause ([`79beccbb`](https://github.com/novis-lang/novis/commit/79beccbbb5868dfe821b83cdcdbff9314a0faf5e))
- **debug**: a production dump record keeps each value's type and size and no value ([`13fb35d9`](https://github.com/novis-lang/novis/commit/13fb35d9fc075d4cd786751f80f38d79771a5ce4))
- **debug**: a recorded request body has its credential fields replaced, listed and marked ([`2f90ce7c`](https://github.com/novis-lang/novis/commit/2f90ce7c61f26b9c41dbf237732693c23193c488))
- **debug**: a recorded request's line carries its memory peak and limit, its handler and its body sizes ([`0435144e`](https://github.com/novis-lang/novis/commit/0435144eaed5e3eb710aff06f5c75b8f1e68d69b))
- **debug**: a recorded uncaught exception carries its frames and its previous chain ([`aa030d1b`](https://github.com/novis-lang/novis/commit/aa030d1b5585bfeaa2b28e86283df044db43b618))
- **debug**: a request an armed capture matches is recorded under its grant, and Core\Debug::recordIfArmed reads one ([`86d3264d`](https://github.com/novis-lang/novis/commit/86d3264da7dc8bdf93215c1f5ab6f7d951738ec3))
- **debug**: a running server records its schedule as a snapshot, and the API serves it and the queues' ([`eb522dcc`](https://github.com/novis-lang/novis/commit/eb522dcc49b632c300968db01d3b186ce5b340f7))
- **debug**: a scheduled run, a queue job and nvs run are recorded as run lines in a runs table ([`c50ed78b`](https://github.com/novis-lang/novis/commit/c50ed78b2ddf59a895f1c96f5af8c7411b507163))
- **debug**: a server arms a capture on its reload endpoint, under its [debug.remote] ceiling, and ends it on its own ([`2e331aec`](https://github.com/novis-lang/novis/commit/2e331aec6df56c309a1fc6eaf9aced5c9121dd2a))
- **debug**: a server's remote debug listener admits only listed keys over mutual TLS 1.3 ([`80ad8d5e`](https://github.com/novis-lang/novis/commit/80ad8d5e4accf32063515914ab74d153c937b391))
- **debug**: an outbound event names its peer and error, and GET /api/outbound groups calls by them ([`be1a564e`](https://github.com/novis-lang/novis/commit/be1a564e8523ce8f23e8e07ed324a6be639cca2f))
- **debug**: every Core\Debug profile and trace names its call site, By site groups them, and the API counts them ([`b03139bc`](https://github.com/novis-lang/novis/commit/b03139bc2852201c81edd225c90aa379c08d7fa2))
- **debug**: every refused request names its cause, and the request list and search filter by it ([`f632491d`](https://github.com/novis-lang/novis/commit/f632491dd6342016758e4e2b10c927f0328ef2b7))
- **debug**: every sign-in to the viewer is logged, and the Settings page lists the newest 50 ([`c500b813`](https://github.com/novis-lang/novis/commit/c500b813f37167df7f2f61c187b30840fc531484))
- **debug**: nvs debug key and nvs debug fingerprint print the two halves a team commits ([`75d2fd55`](https://github.com/novis-lang/novis/commit/75d2fd55f343a4a4ed12919357b6706dc58280d5))
- **debug**: nvs debug link prints the link, and the editor may frame the viewer under a token path ([`bbfd61f4`](https://github.com/novis-lang/novis/commit/bbfd61f4d0dcd5b5994265d53146af8eac866208))
- **debug**: nvs test of a program's tests writes one run line per invocation ([`8c27e465`](https://github.com/novis-lang/novis/commit/8c27e46512f6a7b2933e1747edce855b02bea226))
- **debug**: nvs test records each test's result, and nvs test and nvs run keep their output ([`31b97d9d`](https://github.com/novis-lang/novis/commit/31b97d9d3e9794b1a644bdaf3f74e9fc83558d44))
- **debug**: rate limit, transaction and schema apply calls emit trace events with their store or block as the peer ([`bc39f4c5`](https://github.com/novis-lang/novis/commit/bc39f4c5763f7b92ab2b784b6d5cde21c649a4f3))
- **debug**: sending mail and pushing a job are recorded events ([`e5783011`](https://github.com/novis-lang/novis/commit/e57830113cbeafa30a1bcc2faa1495fba2bec250))
- **debug**: the demo shows a remote developer's capture of the checkout point and its records ([`bec2ec5e`](https://github.com/novis-lang/novis/commit/bec2ec5e47f175a8c05ad1b096393bba1f13e10f))
- **debug**: the index keeps a request's memory, handler and sizes, and the list filters on memory ([`5e1b8289`](https://github.com/novis-lang/novis/commit/5e1b82897272e881bd854ec925abe2f291c38810))
- **debug**: the index keeps each request's time by kind and its repeats, and the API filters and summarises ([`2c5029ed`](https://github.com/novis-lang/novis/commit/2c5029ed971747f647d67ebfc00a2f1f86cd3f67))
- **debug**: the inline debug block links to its request in the viewer ([`2b25d677`](https://github.com/novis-lang/novis/commit/2b25d677db4e430015e55e93f1176ca915569f5d))
- **debug**: the queue worker writes a snapshot of each queue's counts and dead-letter jobs ([`0698802d`](https://github.com/novis-lang/novis/commit/0698802d97dbac34597a651f192f1ce3793db964))
- **debug**: the server's own log lines reach the spool, and the Logs page filters them ([`2a184f22`](https://github.com/novis-lang/novis/commit/2a184f22289894380f49a2313a29a8f08d4acc51))
- **debug**: the service arms, lists and ends a server's captures under the connected key's name ([`e018e0ec`](https://github.com/novis-lang/novis/commit/e018e0ec4135b8626739fd3a34a37139e8a58b7d))
- **debug**: the viewer API lists captured mail and opens one message whole ([`de27cebc`](https://github.com/novis-lang/novis/commit/de27cebce22c39a2b32428688d1d8dce02b13689))
- **debug**: the viewer lists runs at /runs and opens one at /runs/<trace> with the request page's tabs ([`518d6951`](https://github.com/novis-lang/novis/commit/518d69514d3975beb7520270db3735573263dd43))
- **debug**: the viewer's TLS port answers plain HTTP with its https address ([`a9fb09ca`](https://github.com/novis-lang/novis/commit/a9fb09ca1e2a6364a993813bef6e8b03aa60360c))
- **file-transfer**: Core\FileTransfer and its directory backend compile and are registered ([`93371510`](https://github.com/novis-lang/novis/commit/93371510227a4b31a3658613e07549a6789b9596))
- **file-transfer**: a block's FTP, FTPS and SFTP connections are pooled per core and reset before reuse ([`9e63150d`](https://github.com/novis-lang/novis/commit/9e63150d97c4d4271e65535dac7ba9930217166a))
- **file-transfer**: every member of a connection works over SFTP, with reads and writes pipelined 64 deep ([`12631625`](https://github.com/novis-lang/novis/commit/126316256b1fbb336a6aca480cfea1df2e8ba24b))
- **file-transfer**: every member runs over FTPS and anonymous FTP ([`557d30ff`](https://github.com/novis-lang/novis/commit/557d30ffc6bd371ab0320749ecfc65f8643798da))
- **file-transfer**: every member runs over a directory block, and three cases prove it ([`7100dccc`](https://github.com/novis-lang/novis/commit/7100dccc565ad60fea7a220f7d1ba3b1ba803171))
- **file-transfer**: the Core\FileTransfer classes and the directory backend are written, not yet compiled ([`efc7783c`](https://github.com/novis-lang/novis/commit/efc7783cc0469827a2fbe0865ea1d843b03de631))
- **hir**: `@see` resolves a file in the project and a Markdown heading, and records every doc tag target ([`7a452edf`](https://github.com/novis-lang/novis/commit/7a452edf7f8c6c878ef17ef3a5b645b1ed7eba44))
- **hir**: a partial check records what links, member references, attributes and codecs used ([`6a90f062`](https://github.com/novis-lang/novis/commit/6a90f062b64e04c2bb4425a70a69bf3caa83e010))
- **hir**: the autoload map says whether it loads a file, off the path alone ([`5d06f9c2`](https://github.com/novis-lang/novis/commit/5d06f9c2aa2dbc04e50f9fb949fa9fb6eeaa8eb0))
- **html**: Core\Html::attributes writes a map of attributes, and tel joins the scheme list ([`d13bc930`](https://github.com/novis-lang/novis/commit/d13bc930bc4230238de183d6892e90bb8582f485))
- **html**: Core\Html::mergeAttributes merges sets of attributes, the later set winning ([`fb03e3d1`](https://github.com/novis-lang/novis/commit/fb03e3d130c598bb6038c30216568ed5cc9af8e8))
- **imap**: Core\Imap opens a named block, lists folders, searches and fetches a parsed message ([`32a99e18`](https://github.com/novis-lang/novis/commit/32a99e18cc3886dc37b9decdcdaeceb259b735aa))
- **imap**: Core\Imap\Folder moves, flags and deletes, and a directory block is a mailbox on disk ([`cae63270`](https://github.com/novis-lang/novis/commit/cae632703589fb82bcd83adf28c3e207b7b954bf))
- **imap**: an IMAP session signs in over TLS, lists folders, selects, searches and fetches ([`b6cb0658`](https://github.com/novis-lang/novis/commit/b6cb065892eead90a32b5b97f21c553d730804c6))
- **intl**: DateFormat takes a fields option, and every intl enum names its cases ([`6f5ec01e`](https://github.com/novis-lang/novis/commit/6f5ec01ee09b968d4732db68ad1eb7ebb539c16f))
- **io**: Core\IO::lines opens its file at the call and reads one line per step while the loop runs ([`b4f0ca25`](https://github.com/novis-lang/novis/commit/b4f0ca25ecca78673df1494c807ae2a8e2cba7ce))
- **io**: Core\IO::walk reads one folder per step and gives Core\IO\Entry values ([`6c4c8d3b`](https://github.com/novis-lang/novis/commit/6c4c8d3b09b624f6bf9c82cff902903123626d5c))
- **io**: Core\IO::walk takes { skip?: array<string> }, and never opens a folder a pattern matches ([`0c582809`](https://github.com/novis-lang/novis/commit/0c582809d197174bc5b7967ba06c99e9b4bc320e))
- **io**: a folder listing is in byte order and leaves out what the program may not read ([`ad8cc8c4`](https://github.com/novis-lang/novis/commit/ad8cc8c40424f72bb79852df1c1adf809edfe5ff))
- **ir**: W1036 names a prefix or suffix cut written by hand ([`c46b216b`](https://github.com/novis-lang/novis/commit/c46b216bf15cb23ecb51942e8ecad537495c2fc4))
- **ir**: a foreach key over array<E, T> is the case, read with no membership check ([`f442437d`](https://github.com/novis-lang/novis/commit/f442437de394f8e402663fd0a9a3d6aa373028a7))
- **ir**: a run gives a #[TestOnly] type no class row, and Core\Program never lists one ([`4326eec9`](https://github.com/novis-lang/novis/commit/4326eec9de9879f3a418ae53561e8bb9d3d74d35))
- **ir**: a test build refuses a borrowed read after its owner is moved ([`cb0783bd`](https://github.com/novis-lang/novis/commit/cb0783bdb9cbed5e6769889e7ecd232744d61472))
- **ir**: as array<E, T> checks that every key is a case of E ([`dc94bc18`](https://github.com/novis-lang/novis/commit/dc94bc18c8a3123fc969044ee31570ca8347433c))
- **json**: Date, TimeOfDay, DateTime, Duration, Zone and Core\Uuid cross JSON as text ([`7b583c31`](https://github.com/novis-lang/novis/commit/7b583c31b4cf4e259c6d2a1d4f0eba4105109f45))
- **lang**: a union finds an added method only when one block adds it to every class, else E1013 ([`99531b5a`](https://github.com/novis-lang/novis/commit/99531b5aa7ce8a2627ee3700d01124afb21665ff))
- **lang**: an added method named like a member of a compiler-declared interface is E1012 ([`ff2ffe08`](https://github.com/novis-lang/novis/commit/ff2ffe085d04045498aeabecae3de9f673a999c0))
- **lang**: an added method, static method and constant resolve where their block is used, as direct calls ([`d5fed477`](https://github.com/novis-lang/novis/commit/d5fed477e74cc088a956615ff21bfa0563aac5b3))
- **lang**: an added name that meets a member of its type, another block or a subclass is E1011 ([`bada3838`](https://github.com/novis-lang/novis/commit/bada38387590715853d2443edac56b90ecd18ec0))
- **lang**: an added property with only a get hook is computed on each read, and a stored one is E1014 ([`8c576648`](https://github.com/novis-lang/novis/commit/8c576648e5cfad37092f5a1c96706334ad1ee848))
- **lang**: an enum body keeps its methods and constants, and refuses only a property or a nested enum ([`39429e35`](https://github.com/novis-lang/novis/commit/39429e359e80ba148d330621dd40da11b0bdbf19))
- **lang**: an enum method reads its case as $this, and enum constants and static methods are called on the enum ([`0b7af366`](https://github.com/novis-lang/novis/commit/0b7af366fc52bf66a9a552e280bc5cd89b54ddf4))
- **lang**: an extend block on a generic Core class names its type parameters, and a call binds them ([`8e801f0c`](https://github.com/novis-lang/novis/commit/8e801f0c7667c992498d169ca96273de9ecec303))
- **lang**: an extend block refuses new static and new parent as E0338 ([`0c2508b3`](https://github.com/novis-lang/novis/commit/0c2508b3ccff606051ee7e8be699522b5c3e2ece))
- **lang**: an extend block refuses static::, parent:: and yield where an added member has no object ([`1cb09ec7`](https://github.com/novis-lang/novis/commit/1cb09ec72955b778c2a201b52b6cfb918afcda90))
- **lang**: an extend block's nested enum and attribute are named through the type it extends ([`14d0a948`](https://github.com/novis-lang/novis/commit/14d0a94859da757d2915ea699b10307fec640e8c))
- …and 154 more, in the full changes below.

#### Fixes

- every program that keeps a tainted answer declares it tainted ([`3d4b3d44`](https://github.com/novis-lang/novis/commit/3d4b3d44086afa7de50bec4113dd67330b4281c9))
- every test the full gate runs passes after the renames and value equality ([`e72e7444`](https://github.com/novis-lang/novis/commit/e72e74445fde1c2f93124be7f00451417b8f6bfc))
- **agent**: a built-in component's enum card lists its cases ([`4eab55a3`](https://github.com/novis-lang/novis/commit/4eab55a3ccef2bf2630613e47e547d3a254aac3f))
- **arr**: Core\Arr::sort polls the deadline while it reads the array, so a limit passed in its last reorder stops it ([`65489fe3`](https://github.com/novis-lang/novis/commit/65489fe38d63a336e5ecd0276e514cffdf66a21c))
- **arr**: every Core\Arr key parameter takes a uint, as a subscript does ([`983903d5`](https://github.com/novis-lang/novis/commit/983903d5f5e82df8189d67d169f82f2dd083c5cc))
- **cache**: a cache file of any size loads warm on Windows ([`5b6b908c`](https://github.com/novis-lang/novis/commit/5b6b908caba8ee906d198a5044d4473ede9d05bf))
- **check**: E0301 on an undeclared assignment says how to declare the variable ([`05acf806`](https://github.com/novis-lang/novis/commit/05acf806a1d3f942f31f7e29e4f5b3fdd7657523))
- **check**: E0411 on a built-in class names what to compare, not a compareTo to write ([`397ac791`](https://github.com/novis-lang/novis/commit/397ac791a9337c5c3f16032119a06016b1a5d396))
- **check**: an unknown enum case in an anonymous object is E0309, never a code generation panic ([`7960d30b`](https://github.com/novis-lang/novis/commit/7960d30b155561080983edaf0ab206594b16f0ed))
- **ci**: a push never cancels a scheduled or dispatched run ([`301e05b3`](https://github.com/novis-lang/novis/commit/301e05b33ded40218cf5525f902c5d33fc0ec53c))
- **ci**: four more zone-database tests skip Miri ([`c115a735`](https://github.com/novis-lang/novis/commit/c115a735a128cf53f7db55e65e1c83ac2d998d9a))
- **ci**: tested runs in every run, so a green push publishes the dev image ([`50102315`](https://github.com/novis-lang/novis/commit/5010231575d6999bd8ffcb93cc90dcfd5b2d87d5))
- **ci**: the whole-calendar date range test skips Miri ([`8ca2f09e`](https://github.com/novis-lang/novis/commit/8ca2f09e1b386d70d9219ec35968b0d2cdbb15a7))
- **ci**: zone-database time tests skip Miri, the quotient attack compiles, and macOS has its json-api count ([`1c3196b0`](https://github.com/novis-lang/novis/commit/1c3196b0e815d71dc557212b80db6ab6ce0baf11))
- **cli**: --since runs every test a deleted, renamed or outside change reaches ([`bdec9607`](https://github.com/novis-lang/novis/commit/bdec9607fbfae4b8db9f9ba1884060e1e8a35cda))
- **cli**: a compile cache shard folder and its artifacts are private ([`688dd2b0`](https://github.com/novis-lang/novis/commit/688dd2b083f1138f67f904fdcb44243f23deda2d))
- **cli**: a reload's short threads hand their allocator's cached blocks back before they end ([`dcb19fd8`](https://github.com/novis-lang/novis/commit/dcb19fd8044ac276ab0ffaf4e978c92188c13bde))
- **cli**: a request to a test's own listener is armed like every other ([`773eec05`](https://github.com/novis-lang/novis/commit/773eec0538b530ae783bf7c1b72a51e67b7c02b6))
- **cli**: a run that serves one request keeps the small extension pool ([`0d358ed0`](https://github.com/novis-lang/novis/commit/0d358ed02ed8b33a1ae19b6d5b10bfdb7fa8ca9b))
- **cli**: nvs reload fails a server that does not answer, and only the named process serves its pipe ([`d1c21d71`](https://github.com/novis-lang/novis/commit/d1c21d7167b3ee010ef4d2e69530c73e47060ef7))
- **close**: SentMail::isAutoSubmitted follows the naming rule, and names, advisories and attribution are green ([`a81a2099`](https://github.com/novis-lang/novis/commit/a81a2099d4dda38a9e8b0852e7a46ad9d6929500))
- **close**: the editor page's code is in snippets, and the classes reference is rendered again ([`b8fb6164`](https://github.com/novis-lang/novis/commit/b8fb6164e389f904716e8f00dd4878c9f3001843))
- **close**: the goal's code is rustfmt-clean, the website data is rendered, and the [tls.client] page has its questions ([`18670f85`](https://github.com/novis-lang/novis/commit/18670f855dc72cb6aea6d8f2a90a24f33c7b4bbc))
- **codegen**: compile threads keep the caller's priority on Windows, so a busy host compiles an edit in 1 s, not 4 ([`df1ec8c7`](https://github.com/novis-lang/novis/commit/df1ec8c78bd7f27fd3dc65b7a0ddba79cceeae14))
- **config**: a package's restriction names only its own code or Core's ([`48335183`](https://github.com/novis-lang/novis/commit/48335183a9de8ecc53d8ba632d141669f837ac7b))
- **config**: the goal-end close is green, with 33 pages' search questions reread and stamped ([`9f39ba9a`](https://github.com/novis-lang/novis/commit/9f39ba9a08560e45414e116e023990d0cb63c89d))
- **debug**: a finished run's rows are deleted by their own time, its run row by its end, and /api/run gives the cut ([`8c0a7b2f`](https://github.com/novis-lang/novis/commit/8c0a7b2f0019f4d03deecf386b3fdf79833fce7b))
- **debug**: a search's kind error lists every kind it finds, the outbound ones included ([`6489c9b7`](https://github.com/novis-lang/novis/commit/6489c9b7f46af7752032a88fac7ce41c434bd043))
- **debug**: index_max bounds every record in one time order, and the store docs name every run that records ([`50a36f29`](https://github.com/novis-lang/novis/commit/50a36f29d636956e24120c017ebc949380b3fbf1))
- **deps**: curve25519-dalek is 5.1.0, past RUSTSEC-2026-0620, in the workspace and the fuzz lock ([`4f54f5ad`](https://github.com/novis-lang/novis/commit/4f54f5add6c543bfe8f1818710875739ba844c3d))
- **docs**: the callable(static) cases cover their feature, and close is green ([`c6faff71`](https://github.com/novis-lang/novis/commit/c6faff71123f875400ef7a2566d1a119775031d9))
- **examples**: every example and attack keeps a name set can never change in a variable ([`0b4be2f7`](https://github.com/novis-lang/novis/commit/0b4be2f7cba1aa5d1ca09dcf65196fcba361f05d))
- **examples**: every program that keeps a child's or a server's output declares it tainted ([`c63d510f`](https://github.com/novis-lang/novis/commit/c63d510fad7746ab50dc8c2c58a6b1cfa620abbe))
- **examples**: the Novis\Rest\Session examples fake no HTTP reply in a served request ([`0d0214da`](https://github.com/novis-lang/novis/commit/0d0214dac7025a94132d75358f780558a2789bf3))
- **file-transfer**: a directory block reports a link without following it, and a read-only file can be changed again ([`3311c30c`](https://github.com/novis-lang/novis/commit/3311c30c07244185932f15faf3a75c850b70cbc5))
- **hir**: a require through a directory a move plans resolves on Linux and macOS ([`33731b24`](https://github.com/novis-lang/novis/commit/33731b24822357cd7f1cb660587b94a493681fec))
- **host**: a warm nvs run --count counts the same allocations as a cold one ([`a166f5d3`](https://github.com/novis-lang/novis/commit/a166f5d357e545679fcf2ddec3ddc7acdbd4b4f7))
- **imap**: a directory mailbox reaches every file through the capability doors ([`a80feea6`](https://github.com/novis-lang/novis/commit/a80feea6bcac33555dfabaad09b6cb14f4228340))
- **io**: every caller of Core\IO::walk reads Core\IO\Entry values, and an entry's strings are not tainted ([`36f3ce6d`](https://github.com/novis-lang/novis/commit/36f3ce6d498da34dff22a76c67c13566b94080bc))
- **ir**: a lend never crosses a call that runs a toString, an element hook or a park ([`e54fc410`](https://github.com/novis-lang/novis/commit/e54fc41064f8d600e6d5fb3fb95af6465af6c87f))
- **ir**: a store's receiver is held only when a later operand writes its local, and a variadic tail of scalars is plain ([`47509b61`](https://github.com/novis-lang/novis/commit/47509b6150c988d53da5b9e2418d628d1779e769))
- **ir**: an operand read from a local stays alive while a later operand moves that local ([`ba91c922`](https://github.com/novis-lang/novis/commit/ba91c9225d891d20df6678ac04084f2a0bde0007))
- **ir**: every use form of a revoked object throws ([`ffd025b0`](https://github.com/novis-lang/novis/commit/ffd025b09f911a37ddd2757dd06a05604723cbad))
- **ir**: the borrow verifier counts a retain of the owner made earlier in the read's block ([`42fed34d`](https://github.com/novis-lang/novis/commit/42fed34d2c1781527377277e530b9a628810be9c))
- **ldap**: every walk of a filter keeps its levels on the heap ([`631da1de`](https://github.com/novis-lang/novis/commit/631da1de06c010782ff68c259ba355bd60a15c04))
- **links**: a page the website renders may link a site route, and the route is checked against the site's sources ([`db0049fe`](https://github.com/novis-lang/novis/commit/db0049fee1a5495130428f664982d4f0f9e91ca5))
- **links**: an enum case fits a link parameter narrowed to cases of its enum ([`e3fc54de`](https://github.com/novis-lang/novis/commit/e3fc54de3763a21d21760181efb5826f9a0d17c3))
- **lsp**: a doc tag in an attribute declaration's doc offers no method tags ([`6f7f6880`](https://github.com/novis-lang/novis/commit/6f7f68806271bdc57a5945e0251dfbdecd62a519))
- **lsp**: a link to a route of a file the editor left out is not E0754 ([`b5a2d795`](https://github.com/novis-lang/novis/commit/b5a2d79550f48363865434a175c4b20c7c470d66))
- **lsp**: a panic on an editor worker is logged, and its entry is skipped until its file changes ([`d80f5103`](https://github.com/novis-lang/novis/commit/d80f510359c7c1cd4867b836c185fbdf2f3992e3))
- **lsp**: a type rename that moves its file passes the check, because autoload finds the planned path ([`92818a97`](https://github.com/novis-lang/novis/commit/92818a978d2589fbeb4c635479dcae93d3a32926))
- **lsp**: a type the file already writes qualified is completed qualified ([`57267b3b`](https://github.com/novis-lang/novis/commit/57267b3b36f4d0944cab43077bb940bed418c793))
- **lsp**: an arm over a nullable enum offers null once, and case rows sort first ([`c2bccc9f`](https://github.com/novis-lang/novis/commit/c2bccc9f1368a8adf8663841f1b9663006a93b93))
- **lsp**: an attribute declaration is on its file's declaration surface ([`0c626ae6`](https://github.com/novis-lang/novis/commit/0c626ae63c18088ef3c541b84308eedf5f47ef23))
- **lsp**: the class written in front of :: opens the class, not the member ([`3e998505`](https://github.com/novis-lang/novis/commit/3e9985053a276b9548e0f9c5eabf4f67fdd5228c))
- **mail**: a received date, id, address, status and flag are read within their bounds ([`c1364634`](https://github.com/novis-lang/novis/commit/c1364634055254e6c09dfb7577ffbd96fa7f6abb))
- **mail**: the class table names Attachment and Preview by their own modules, and the close's texts are current ([`5860b414`](https://github.com/novis-lang/novis/commit/5860b414ccf8a262a0cecd542c0b01b88aa6ab04))
- **mail**: the identity printer reproduces every receiving-mail and IMAP example and bench ([`120de171`](https://github.com/novis-lang/novis/commit/120de1711df83018b9927066f88531b2d11091f9))
- **mail**: the mail tests hold under Miri and ASAN, and send owns its endpoint ([`e953ca07`](https://github.com/novis-lang/novis/commit/e953ca07db76c1e1d4da8702e1c78083d28d4bf4))
- **meta**: a directive row carries its prose card as help, and review hashes that card ([`851534d1`](https://github.com/novis-lang/novis/commit/851534d1097bc3d9d0d7dd60c4b69a64b1972efc))
- **names**: Date's calendar members are reads, as DateTime's twins are ([`ed1ff246`](https://github.com/novis-lang/novis/commit/ed1ff246a92ec533a233ba11b9890d75993698c3))
- **nv**: `bun nv viewer --demo` runs copies of `nvs` and its writer, so `cargo build` works while it runs ([`22108970`](https://github.com/novis-lang/novis/commit/22108970a2aa49386b2c34a525f05dd5d6b2d24a))
- **nv**: a recording masks the system a browser's User-Agent names ([`fe5a89fb`](https://github.com/novis-lang/novis/commit/fe5a89fbb38cf702f6377891d59e2c41888a9765))
- **nv**: an nginx block that opens stream or mail is checked at nginx's main level ([`25d78441`](https://github.com/novis-lang/novis/commit/25d784417e84b98db55107652df17c47e43b66c2))
- **nv**: bun nv against lists an edited program apart when both binaries lower its new source alike ([`e2daf673`](https://github.com/novis-lang/novis/commit/e2daf67372acfbd19f240a928a041bf233a8145a))
- **nv**: directives reads a source file up to its test module, not its first cfg(test) item ([`db7db14c`](https://github.com/novis-lang/novis/commit/db7db14c952bb7e2e66c8fcb24bd833fe5a72775))
- **nv**: site --check apps runs each app as a fresh clone has it ([`0bb8f22f`](https://github.com/novis-lang/novis/commit/0bb8f22f7087893cdcf0c808fc0693cbfec98c8a))
- **nv**: the tool selftest passes after the member renames ([`0e5ed842`](https://github.com/novis-lang/novis/commit/0e5ed8420a8b5f8e7d5b82375c1051ffee272aa4))
- **path**: Core\Path::matches asks the memory ceiling before it parses a pattern ([`d8d2f252`](https://github.com/novis-lang/novis/commit/d8d2f2526600dc864ad3271933d012347ac1ee0b))
- **pdf**: a font-family name that names no font is listed in Rendered::dropped ([`2cef5459`](https://github.com/novis-lang/novis/commit/2cef5459263384622d5e7fe84f56475c073937af))
- **registry**: the output of nvs and an error's message are kept as tainted text ([`9636325f`](https://github.com/novis-lang/novis/commit/9636325f95e66da0d8fa069ba9e03eb65f9b339f))
- **release**: a bare `@word` in the release notes is a code span, not a GitHub mention ([`34bd6729`](https://github.com/novis-lang/novis/commit/34bd6729f46043b12d2629700b3fe45197ec3f05))
- **release**: a release fails when any commit after the build changes shipped code ([`c2f0ab7f`](https://github.com/novis-lang/novis/commit/c2f0ab7f2872a403f6bc763583aa249c78472afe))
- **router**: a route or command value typed Core\Queue\Id is bound through its parse ([`b6cfcd57`](https://github.com/novis-lang/novis/commit/b6cfcd579f3fe632c8dd138b1cc814dd18e15e55))
- **runtime**: a Core object is the Comparable or Parses the checker accepts it as, at run time ([`28a4d7a6`](https://github.com/novis-lang/novis/commit/28a4d7a6bf239a982df521d7bec383c37a36db33))
- **runtime**: a call through Parses or Comparable reaches a Core receiver's native method ([`2f3d849a`](https://github.com/novis-lang/novis/commit/2f3d849a52cc38336ace711aea9412f97039f971))
- **runtime**: a deadline batch reads the deadline once more when it finishes ([`0d53bd26`](https://github.com/novis-lang/novis/commit/0d53bd26ab7ac03e7374330817f15cd55fb666ac))
- **runtime**: a memory FATAL after a lowered ceiling reports what was held under it ([`2a3030cb`](https://github.com/novis-lang/novis/commit/2a3030cb3d3c433f980c65472bf658e2f0529701))
- **runtime**: a path under the data folder's cache and run is refused whatever a grant covers ([`97d3e8f5`](https://github.com/novis-lang/novis/commit/97d3e8f5a873224d596104054c7ca82a8a671291))
- **runtime**: a payload never writes a revocable object's hidden slot, and a refused map write links nothing ([`dc3c15bc`](https://github.com/novis-lang/novis/commit/dc3c15bcd3265e61ae36b120d35f17dad8c21c27))
- **runtime**: a request's sent file is charged to max_output once, and a later sendFile replaces the charge ([`fd3d7742`](https://github.com/novis-lang/novis/commit/fd3d7742cc6c72047836fca9e782bfdcafb19852))
- **runtime**: a safe helper call checks the slice against the helper's arity ([`98862aa6`](https://github.com/novis-lang/novis/commit/98862aa6a54f4112857d78d2e231c0e6b91dfa22))
- **runtime**: a sent file a test request reads is held to the test's memory limit ([`0967761c`](https://github.com/novis-lang/novis/commit/0967761ca6c41796dd2dd2f4a4f45556c0aed083))
- **runtime**: a sole string cut to less than half its capacity is copied out and frees the rest ([`70fa3036`](https://github.com/novis-lang/novis/commit/70fa30368aff79d293b1185ca1e5520e5f99cb8a))
- **runtime**: a task child keeps its request's grants and memory ceiling ([`5f082458`](https://github.com/novis-lang/novis/commit/5f082458ca24a0efde4d29999f314e754ee0efca))
- **runtime**: an in-place array result appends where the built one does, and append walks no keys ([`4f991f9c`](https://github.com/novis-lang/novis/commit/4f991f9c253876051e0ad2cf93ffa003db74bb07))
- **runtime**: the server's waiting lines are written at one instant ([`69d68060`](https://github.com/novis-lang/novis/commit/69d6806046216a01682272092148c6985dd3f911))
- **server**: a waiting request's connection stack is back to 8.3 idle and 11.0 request pages ([`94d0dce0`](https://github.com/novis-lang/novis/commit/94d0dce0992f15c334b0a12b9903e281085df599))
- **server**: the development host check asks the socket peer, and its 421 says what to add ([`bcaf48ac`](https://github.com/novis-lang/novis/commit/bcaf48ac8289872a1a624cd320b705e6271debd3))
- **session**: a CSRF token for a visitor with no row stores no session ([`886f1b3b`](https://github.com/novis-lang/novis/commit/886f1b3bfdc9247e72552d19448833950154509e))
- **site**: a shot whose text differs names the first line that differs ([`ffe86543`](https://github.com/novis-lang/novis/commit/ffe86543e96ee66aad1fd2a3c1b3ea393e28d17f))
- **site**: a viewer shot opens once its runs and the browser's sign-in are listed ([`d38681b7`](https://github.com/novis-lang/novis/commit/d38681b742bdc14fbfe95317cbcea6b15f83edf9))
- **site**: the Queries shot lists its repeated query first on every machine ([`d493bab7`](https://github.com/novis-lang/novis/commit/d493bab7fbe0a451f4abae10c1853070719cfaf4))
- **site**: the Runs shot lists its two jobs in one order on every machine ([`60670125`](https://github.com/novis-lang/novis/commit/606701259f2a35c7d6b9ed27d49706eed5eac74b))
- **site**: the TLS page's examples pass the site check, and the TLS failure rule is shipped ([`c622da6a`](https://github.com/novis-lang/novis/commit/c622da6a82a2b6f4fdecc333b06ce6058ac5704e))
- **site**: the debug-viewer shots show the Mail tab, and a picture a snippet reads needs no shot ([`f42d1986`](https://github.com/novis-lang/novis/commit/f42d19863600c97cffc1f24cfcb1ace4fff9393b))
- **site**: the goal-end check of taint-fail-closed is green ([`afa2f4cc`](https://github.com/novis-lang/novis/commit/afa2f4cc14c3a17fc2b0c45819d932d9c18ecefe))
- **spool**: a run's exception, frames and dumps name files relative to the working directory ([`7a825c9e`](https://github.com/novis-lang/novis/commit/7a825c9ec92e409f46307b7e3eec1accf33a3941))
- **spool**: the anchor test reads the working directory the anchor itself read ([`593ca68b`](https://github.com/novis-lang/novis/commit/593ca68bb3fe741251492d9181124d857476ed12))
- **ssh**: ChaCha20-Poly1305 packets align as OpenSSH's do, and interop tests run against sshd and vsftpd ([`0314ec90`](https://github.com/novis-lang/novis/commit/0314ec9048d13751b87aa07e0840e083533b399c))
- …and 40 more, in the full changes below.

#### Performance

- **arr**: the 57 Core\Arr members are measured against arr.rs as it is, and their perf proofs are current ([`a3b468ff`](https://github.com/novis-lang/novis/commit/a3b468ff0438b15aa8930c59faf917d189d26235))
- **arr**: the Core\Arr members are measured again after the uint-key fix ([`6eaef338`](https://github.com/novis-lang/novis/commit/6eaef338bb9e7d1c97246f466078752104e1ada2))
- **classes**: the class chapter's nineteen figures are measured again ([`281d54cf`](https://github.com/novis-lang/novis/commit/281d54cf948d32f24d8d90c37ecf4a433abef909))
- **codegen**: machine code is generated on every core, below normal priority, with the bytes one thread writes ([`fa19b89a`](https://github.com/novis-lang/novis/commit/fa19b89aef3691b6746b4814e24e3b9d5f02b612))
- **db**: an open's pool lookup hashes each block's TLS keys borrowed, with no allocation ([`2c23d5c9`](https://github.com/novis-lang/novis/commit/2c23d5c9edb2b4bd2ed8f069436961354ae4d61f))
- **debug**: every member whose source the viewer goal changed is measured again ([`73fd30ed`](https://github.com/novis-lang/novis/commit/73fd30ed27d089f55f7e2b41bb37fd7c98635eed))
- **file-transfer**: every Core\FileTransfer member has its figure, recorded after the last card changed ([`76262098`](https://github.com/novis-lang/novis/commit/76262098d249556b8832b6b1132d7e7d13d5b5e4))
- **http**: the 28 Core\Http member figures are measured on the current http.rs ([`89c7ead4`](https://github.com/novis-lang/novis/commit/89c7ead4a9054ec4d86dc2c417e4d96565954998))
- **http**: the 33 Core\Http figures the TLS messages made stale are measured again ([`1377d785`](https://github.com/novis-lang/novis/commit/1377d7852fb35c9c3cec5cedce760927fb1c6abb))
- **imap**: a directory mailbox's search looks up only the flags files its listing shows ([`a8ba601c`](https://github.com/novis-lang/novis/commit/a8ba601cd5bef846081bd6e13babdc76162bf91b))
- **imap**: a directory mailbox's search stats each message it reads once, not twice ([`528473d6`](https://github.com/novis-lang/novis/commit/528473d69e55c89d470f9062ff3c3a5bfb4df869))
- **io**: every Core\IO and Core\Path bench is measured again, and the new benches have their budgets ([`a6508b40`](https://github.com/novis-lang/novis/commit/a6508b404f4095b1bca19f2c4d8abec4601052ab))
- **lang**: the testing chapter's 11 figures are measured on the formatted examples ([`e0751fca`](https://github.com/novis-lang/novis/commit/e0751fca3d13d38e749196823b0743e21be3587a))
- **lang**: the types and classes chapters' 41 figures are measured on the rendered tree ([`06f32f34`](https://github.com/novis-lang/novis/commit/06f32f344f563526629fc3653db14143ced4b19f))
- **lang**: the types, expressions and classes chapters are measured again after their render ([`c97644c6`](https://github.com/novis-lang/novis/commit/c97644c63bcf5a36f70fe3c2a3dda5e869f64fa0))
- **ledger**: every Core\Imap and Core\Mail\Message bench the stage 6 fixes reached is measured again ([`3fa9c2a6`](https://github.com/novis-lang/novis/commit/3fa9c2a6dded6ad6db48c06309557e255946f455))
- **ledger**: every bench the mail-receive goal reached has a current figure ([`78a4ce92`](https://github.com/novis-lang/novis/commit/78a4ce9274b9ca325ba72a30cc2a452e63a516f4))
- **lsp**: whitespace and comments between declarations re-queue no reader ([`1117cd5b`](https://github.com/novis-lang/novis/commit/1117cd5bbcfdead5a607c74c25932c298ffb6a59))
- **mail**: Core\Mail::send, ::preview and Address::of are measured again after the module split ([`d72ce698`](https://github.com/novis-lang/novis/commit/d72ce6984a0e9c939787e5938e5bd8a984b7ee0d))
- **mail**: parse, header and Report::recipients are measured again ([`5af19e0a`](https://github.com/novis-lang/novis/commit/5af19e0a4b9960b93395a0eefcd928c891b91d6b))
- **mail**: the fifteen new mail benches each have a share of the bench budget ([`192ae33e`](https://github.com/novis-lang/novis/commit/192ae33e9fd0b156cb7be6b54c36b90391f769dc))
- **mail**: the mail, Core\IO and Core\Mime members each have a current perf record ([`59b4fbcd`](https://github.com/novis-lang/novis/commit/59b4fbcdfe9e2ce5faed37914388ce4332d351e6))
- **proofs**: every member route-values moved is measured again on the release binary ([`d0fb9381`](https://github.com/novis-lang/novis/commit/d0fb9381f08dfed03d3894c5a02236d1f4af2854))
- **proofs**: the Core\Uri members are measured again after the goal's rustfmt pass ([`e2fe0fbc`](https://github.com/novis-lang/novis/commit/e2fe0fbcce5d4bb1f686e2791dd9310f60b28941))
- **proofs**: the classes and enums chapters, Core\Test and Core\Ast are measured again, with extend blocks ([`31518aaa`](https://github.com/novis-lang/novis/commit/31518aaa6296b57c1b61933447dd2b9607ec3311))
- **proofs**: the member benches stages 4 and 5 made stale are measured again ([`22269cb5`](https://github.com/novis-lang/novis/commit/22269cb53daaf51200373f67d37331ca918b4796))
- **proofs**: the members the review pass reached are measured again ([`342aeed5`](https://github.com/novis-lang/novis/commit/342aeed5f297c6b20b6756a0611e769f0c030c56))
- **runtime**: the allocator's block cache and memory counters share one thread-local, looked up once per allocation ([`32ab6ac5`](https://github.com/novis-lang/novis/commit/32ab6ac56335b52b7d9d2acb189f2de59430ffd6))
- **scaling**: a reload ladder holds a body edit's work flat as the program grows ([`f8ba451d`](https://github.com/novis-lang/novis/commit/f8ba451dcffbed4046d187adba2256c0885ba62b))
- **stdlib**: Mail parse, header and the Html members are measured again after stage 9's layout fixes ([`6926b69a`](https://github.com/novis-lang/novis/commit/6926b69aa0403491ee3a0603338dba5f607d5005))
- **str**: every Core\Str member is measured at the whole-grapheme tree ([`ef4aa5c4`](https://github.com/novis-lang/novis/commit/ef4aa5c4003132f1c2b494c13f6d219bedb1fddc))
- **time**: every Core\Time member is measured again after the time-values changes ([`8499339b`](https://github.com/novis-lang/novis/commit/8499339ba5794bd9d545d8b8371af20706abeafd))
- **time**: the Core\Time benches are measured again after fromClock's fix ([`c9c3bd3a`](https://github.com/novis-lang/novis/commit/c9c3bd3ab244609efe55550f6adc18548f1e15bd))
- **types**: the Core pre-pass lowers a method's parameters twice only when it keys its subject ([`e46d0b07`](https://github.com/novis-lang/novis/commit/e46d0b07617c21fa4166dc567846c13a6fd2b8f2))

#### Formatter

- **fmt**: attribute declarations format at file scope and in a class body ([`6a942d58`](https://github.com/novis-lang/novis/commit/6a942d58e3e8f3626bf945e7cb81aff8c446723e))
- **fmt**: the snapshot worker, the outbound API test and the HTTP peer are formatted by rustfmt ([`ed2a893e`](https://github.com/novis-lang/novis/commit/ed2a893e1f061a8a83c32016ef5382a0bd26fe7e))
- **fmt**: the two Miri ignores of mail::receive's nesting tests are formatted by rustfmt ([`9edf1fd2`](https://github.com/novis-lang/novis/commit/9edf1fd2de676387dc1ce353042582f10e1a149d))

#### Other

- Revert "wip(loop): the unfinished slice of session 1569" ([`14d6a34a`](https://github.com/novis-lang/novis/commit/14d6a34a9903c3e4a72319a243176550b87f55cb))

[Full changes](https://github.com/novis-lang/novis/compare/v0.0.5...v0.0.6) — 1338 commits.

## [0.0.5] - 2026-11-21

### Breaking changes

- `Core\Time::fromIso` and `Core\Time::fromEpoch` are removed. The same methods are on `Core\Time\Instant`, with the same arguments. Use `Core\Time\Instant::fromIso` and `Core\Time\Instant::fromEpoch`. The compiler error names the new method and offers a fix that writes it.
- `Core\Time::parse` is removed. The same method is on `Core\Time\DateTime`, with the same arguments. Use `Core\Time\DateTime::parse`. The compiler error names the new method and offers a fix that writes it.
- `Core\Time::at` is removed. It built a `DateTime` from a year, a month, a day, a zone and time options. Use `Core\Time\DateTime::fromIso('2024-03-01 09:30', $zone)`, or `Core\Time\DateTime::at(Core\Time\Date::at(2024, 3, 1), Core\Time\TimeOfDay::at(9, 30), $zone)`.
- The enum `Core\Time\DateTime::Weekday` is removed. The same seven cases are in `Core\Time\Weekday`. Write `Core\Time\Weekday::Monday` where the program has `Core\Time\DateTime::Weekday::Monday`.
- `Core\Time\DateTime::weekday` returns a `Core\Time\Weekday` case. `Core\Time\DateTime::next` and `Core\Time\DateTime::previous` take a `Core\Time\Weekday` case. Write `Core\Time\Weekday::Friday` where the program has `Core\Time\DateTime::Weekday::Friday`.
- `Core\Session::start` is removed. The first call of any `Core\Session` method opens the session from the session cookie. Delete the call to `Core\Session::start`. If your program reads the session identifier itself, for example from a header, call `Core\Session::openWithIdentifier` first.
- `Core\Session::set` is removed. Each value in the session has a lifetime, and you choose it when you save the value. The `[session] ttl` setting is replaced by `short_lived` and `long_lived`. Use `Core\Session::setShortLived` for a login or other value that ends when the browser closes. Use `Core\Session::setLongLived` for a choice the visitor should keep, such as their language.
- `Core\Session::setSecret` is removed. A secret in the session has a lifetime, the same as any other value. Use `Core\Session::setShortLivedSecret` for a secret of a login, such as an access token. Use `Core\Session::setLongLivedSecret` for a secret of the device.
- `Core\Session::clear` and `Core\Session::destroy` are removed. Three new methods delete values by their lifetime, or delete the whole session. To sign a user out, use `Core\Session::clearShortLived`. To delete the whole session, use `Core\Session::clearAll`. To delete only the long-lived values, use `Core\Session::clearLongLived`.
- `Core\Session::remove` inside `Core\Html::later` or `Core\Task::runAfterResponse` does not compile. Where the compiler cannot see the call, it throws a `LogicError`. Call `Core\Session::remove` in the main part of the request, before the response is sent.
- An attribute without a name, `#[{ path: '/users' }]`, is removed. A `type` alias after `#[` does not compile any more. Declare the attribute with `attribute Route on method { path: string }` and write `#[Route(path: '/users')]`. The error on a `type` alias offers a fix that writes the declaration.
- `Core\Attributes::get<Table>` returns only the attributes written as `#[Table(...)]`, so two attributes with the same fields are not mixed up. For a method that a class inherits and does not override, `get` and `all` return the attributes its parent class wrote on it. `Core\Reflect\AttributeInfo::name` returns the full name of the declaration. Name an attribute declaration between `<` and `>`, as in `Core\Attributes::get<Table>(User::constructor)`. A shape such as `get<{name: string}>` does not compile.

### New

- A class with no parent class can implement `Revocable`, so that the program can say an object is no longer valid. After `$object->revoke()`, every `Core\ObjectMap`, `Core\ObjectSet` and `Core\Heap` removes the object immediately. Any other use of it throws `RevokedObjectError`, and its message names the line of the `revoke()` call.
- `nvs test --mutate=Shop\Cart` makes mutants only in the code you name, and `#[NoMutate]` keeps a class or a method out. `--since main` makes mutants only on the lines you edited, and a run compiles the program once. Survivors you checked go in `mutants.toml`, and the report lists the others by method.
- An attribute is declared with `attribute Table on class { name: string }`, and the words after `on` list where it may be written. An attribute declared inside a class may be used only by the classes that extend it. `repeatable` allows more than one use on the same declaration.
- `nvs reload` makes a running `nvs serve` use the code and configuration on disk at once, and waits until the server has compiled each changed program. It prints each error with its file and line. The exit code is `0` when the server uses every new file, `1` when a file has an error and `2` when no server runs.
- `nvs code` reads and saves the editor's index file, a list of every name in the project and every place it is used. A call analyses only the files whose content changed, so it is faster. `nvs code calls` and `nvs code reach` take several methods in one call.
- `Core\Test::run` runs your program as a command, with the arguments you give and an optional `stdin`. It returns a `Core\Test\RunResult` with the exit code, the standard output and the standard error. The program runs inside the test's own process.
- `Core\Test::logs` returns the log records written in the current test. The list includes the records of each request and each run the test started. Each record has `level()`, `message()` and `fields()`.
- `Core\Test::sentMail` returns the messages your program sent in the current test. Each one is a `Core\Test\SentMail`, and its methods return the values given to `Core\Mail::send`.
- Under `nvs test`, `Core\Mail::send` sends nothing and opens no connection. It still checks the capability, the mail settings and every address. `Core\Test::sentMail` returns the message.
- `Core\Test\Response::error` returns the class and message of the error that stopped a request, such as `RuntimeError: no stock`. It returns `null` when the request did not fail.
- `Core\Test::request` has new options: `clientIp`, `scheme`, `cookies`, and the body options `json`, `form`, `multipart` and `contentType` of `Core\Http\Client`. The response is the one a server sends. A write from another site gets `403`, and a `HEAD` request gets no body.
- `#[Test(env: [...])]` sets environment variables for one test. `Core\Env` reads them in the test and in each request and run it starts. Other tests do not see them.
- In a test with `#[Test(at:)]`, `Core\Time::sleep` ends at once and moves the test clock forward. A timeout of `Core\Task::all` and the time to live of a `Core\Cache::memory` entry use the same clock. Without `at:`, a sleep waits in real time.
- A callable in `Core\Html::later` can read the request with `Core\Request`. The path, the query, a header, a cookie and the route parameters are the same as in the main script. A body read in the callable throws a `LogicError`.
- `Core\Time\Weekday` is the enum of the days of the week, from `Monday` to `Sunday`. `Core\Time\Date::weekday` and `Core\Time\DateTime::weekday` return one of its cases.
- `Core\Time\Instant::fromIso` reads a timestamp such as `2024-03-01T12:00:00Z` and returns an `Instant`. `Core\Time\Instant::fromEpoch` builds an `Instant` from the number of seconds since 1 January 1970.
- `Core\Time\Date::fromIso` reads a date such as `2024-03-01`. `Core\Time\TimeOfDay::fromIso` reads a time such as `09:30` or `09:30:15.5`. A string literal in either method is checked when the program compiles.
- `Core\Time\DateTime::fromIso` reads a local date and time, such as `2024-03-01 09:30`, in the zone you give. `Core\Time\DateTime::at` builds a `DateTime` from a `Date`, a `TimeOfDay` and a zone. `Core\Time\DateTime::parse` reads text in a pattern you choose.
- `Core\Time\Date::year`, `Core\Time\Date::month` and `Core\Time\Date::day` return the parts of a date as numbers. `Core\Time\Date::weekday` returns a `Core\Time\Weekday` case, and `Core\Time\Date::dayOfYear` returns the day of the year from `1`. `Core\Time\Date::isLeapYear` checks if the year is a leap year.
- `Core\Time\DateTime::year`, `Core\Time\DateTime::month`, `Core\Time\DateTime::day`, `Core\Time\DateTime::hour`, `Core\Time\DateTime::minute`, `Core\Time\DateTime::second` and `Core\Time\DateTime::nanoseconds` return the parts of a date and time as numbers. Each one reads the clock in the zone of the value. `Core\Time\DateTime::year` returns an `int`, and the others return a `uint`.
- `Core\Time\TimeOfDay::hour`, `Core\Time\TimeOfDay::minute`, `Core\Time\TimeOfDay::second` and `Core\Time\TimeOfDay::nanoseconds` return the parts of a time as numbers. Each one returns a `uint`.
- `Core\Time\Instant::in` takes a zone written as text, such as `$instant->in('Europe/Berlin')` or `$instant->in('+05:30')`. The name is checked when the program compiles, and a wrong name does not compile. Every other method that takes a zone accepts text in the same way.
- `Core\Time\Zone::of` with a name written in quotes is checked when the program compiles. An unknown name, or an offset such as `'+02:00'`, does not compile. A name in a variable throws a `RuntimeError` when the program runs.
- `Core\Session::setShortLived` saves a value that is deleted when the browser closes, or after `[session] short_lived` without a request. `Core\Session::setLongLived` saves a value that stays after the browser closes, for `[session] long_lived`. Use the short lifetime for a login and the long one for a choice such as a language.
- `Core\Session::setShortLivedSecret` and `Core\Session::setLongLivedSecret` save an encrypted secret with a short or a long lifetime. `Core\Session::getSecret` reads both, and `Core\Session::get` returns `null` for them.
- `Core\Session::clearShortLived` deletes every short-lived value, and `Core\Session::clearLongLived` deletes every long-lived value. Both give the session a new identifier. `Core\Session::clearAll` deletes the whole session and tells the browser to delete both session cookies.
- `Core\Session::openWithIdentifier` opens the session under an identifier your program read itself, for example from a header. It reads no cookie and sends no cookie. It must be the first `Core\Session` call of the request.
- `Core\Session::get`, `Core\Session::remove` and `Core\Session::regenerate` open the session on their first use. In a program that handles no request, they throw a `LogicError`. `Core\Session::get` returns `null` for a short-lived value after the browser closes.
- The session saves only the keys that a request changed. Two requests that change different keys at the same time keep both changes. `Core\Session::regenerate` keeps every value, also a value that another request saved while it ran.
- `Core\Csrf::token` and the `Core\Passkey` methods that save or check a challenge open the session on their first use. You do not call anything before them. In a program that handles no request, they throw a `LogicError`.
- `Core\Reflect\ClassInfo::parent` returns the name of the class this class extends. It returns `null` for an interface and for a class that extends nothing. Call it in a loop to read the attributes of each parent class.
- You can write `#[Core\Router\Target]` on a `callable` parameter and `#[Core\Router\Params]` on an `array` parameter. Your method then takes a route method and its values, the way `Core\Router::url` does. When a call writes the route method directly, the compiler checks it like a link.
- A `[[restrict]]` table in `package.toml` says that a class, a method or a namespace may be used only in some places. A use outside those places does not compile. A call through `mixed` or `Core\Reflect` throws a `LogicError` when it runs.
- After an array property, a property path can use `@key` for an element's key and `@value` for the element, such as `authors.@value.name`. A path converted while the program runs is checked in the same way. `Core\Reflect::steps` lists both steps.
- You can pass a string literal to a parameter whose type is a union of a class and one `string<propertyPath<T>>`, `property<T>` or `propertyPath<T>`. The compiler checks the literal as that type.
- `nvs code refs` lists a route method passed to a `#[Core\Router\Target]` parameter as a use of that method.
- In the output of `nvs meta --json`, the description of a `@param` keeps its line breaks.
- When a request is recorded, each call to `Core\IO::read`, `Core\IO::readText`, `Core\IO::readBytes`, `Core\IO::write` and `Core\IO::append` is saved with its line and its file path. The editor shows the number of these calls and their time above the line.
- `Core\Json::isValid` checks a document without building its values, so it is faster and uses less memory. It returns `true` for a valid document that is too large to decode under the memory limit.
- On a file that cannot seek, a method called after `Core\IO\File::readLine` throws an error. No bytes of the file are lost.
- `foreach` gives the key and the value of a `Core\ObjectMap`: write `foreach ($map as var $key => var $value)`. A class of your own can do the same by implementing `KeyedIterable<K, V>`.
- `nvs test CartTest.nvs:42` runs the test that contains line 42. `nvs test --since main` runs only the tests that reach code you changed since the git branch `main`.
- A `///` comment above a field of a shape or an attribute describes that field. The editor shows the comment when you type the field's name or point at it.
- The attributes of `Core`, such as `#[Core\Route]`, are checked like your own attributes. One written in a place it does not allow is the error `E0874`. A second `#[Core\Access]` or `#[Core\Api]` on one declaration is the error `E0763`.
- A `[[schedule]]` entry with `on = "reload"` also runs when a check of the program files replaces a program or finds an error. It runs once for the whole check, not once for each program. `Core\Script::arguments()` has two more keys: `programs`, the number of programs replaced, and `failed`, the number of programs with errors.
- The server writes one `program reloaded` line to its log for each program it replaces. A program that does not compile writes one `program reload failed` line, with the first error and its file and line.

### Faster

- `Core\ObjectMap` and `Core\ObjectSet` are faster. A lookup with a `string`, `int` or object key costs about the same as a lookup in an array. A `foreach` over either does not copy it.
- `Core\Time\Zone::fixed` with a written offset, such as `Core\Time\Zone::fixed(5h30m)`, is built once when the program compiles. Each use of it costs no call and no memory.
- A request with a body of 16 KiB or less is sent in one write, together with its headers. A larger body, or a body that reads a file, is sent in two writes.
- `Core\IO\File::readLine` reads ahead into a buffer, so reading a file line by line is faster. Each open file that has read a line uses about 8 KB more memory while it is open.
- `Core\Arr::groupBy` and `Core\Arr::groupCounts` copy a group's key only when the group is new. They allocate less memory and run faster on large arrays.
- `Core\Db\Connection::query` and `Core\Db\Connection::queryEach` create the column names once for each result. Every row uses the same names, so reading many rows is faster and allocates less memory.
- `Core\Json::decodeAs` matches each key with less work and finds each class's constructor once per call. Decoding a list of objects allocates only the objects and their strings.

### Fixes

- `Core\Session::get` inside `Core\Html::later` returns the value saved in the session of the request. This also works when the main part of the request did not use the session.
- A `PropertyGuard` whose `beforePropertyUnset` replaced the array could make `unset($object->property[$key])` use the old, freed array. Now the `unset` removes the key from the array the property has after the guard.

### Internal changes

600 further commits: docs (396), chore (109), test (71), refactor (18), build (4), wip (2).

### Details

#### Features

- **bench**: bench-compare --direct prints each HTTP peer's CPU time per request with no proxy ([`2e308811`](https://github.com/novis-lang/novis/commit/2e3088115e32873eb9fc579c0d801ae39d55d992))
- **bench-compare**: --reps-check reads whether three of five passes give the recorded medians ([`0a0aa84b`](https://github.com/novis-lang/novis/commit/0a0aa84bbd0ed8a906f9aacd8c2027091894368b))
- **bench-compare**: .NET is a peer, an ASP.NET Core minimal API on Kestrel behind the same nginx ([`95fb05fa`](https://github.com/novis-lang/novis/commit/95fb05faa6639142f7f8dde4fb4ee8afdf99cb6f))
- **bench-compare**: Node.js is a peer, behind the same nginx, with a cluster worker per cpu ([`99303230`](https://github.com/novis-lang/novis/commit/993032307d68ff3e4d4bf1e0176bbda342bd667a))
- **bench-compare**: Python is a peer, an ASGI program under uvicorn behind the same nginx ([`3c167478`](https://github.com/novis-lang/novis/commit/3c1674783c70d6a5ea49e3e049f64abb152466e5))
- **bench-compare**: a recording builds each image once, checks answers on rep 1, and keeps an unchanged row ([`841fd3f5`](https://github.com/novis-lang/novis/commit/841fd3f50fbb3b219d69db026471726385b159b9))
- **bench-compare**: a row run writes the record after each row, so a stopped run leaves its finished rows ([`d676c2f8`](https://github.com/novis-lang/novis/commit/d676c2f8fb6e5bb9ac52eedb25781486663fe5bc))
- **bench-compare**: a run walks a plan counted before it starts, and the record says where its time went ([`09d59175`](https://github.com/novis-lang/novis/commit/09d5917573475cc99dc3886e03a9ea5644b0e159))
- **cache**: the shared tier's client reads a hash and moves a key ([`9bdd0634`](https://github.com/novis-lang/novis/commit/9bdd06344d4db25964083dff0d4033e50f9cb0ef))
- **check**: a copy that moving one statement removes is warned as W1032 or W1033 ([`f26dc6ad`](https://github.com/novis-lang/novis/commit/f26dc6add7cad9a257ff78e1cc660d88ae92e66b))
- **cli**: a hidden --no-cheaper-forms compiles every form as written ([`d39d487b`](https://github.com/novis-lang/novis/commit/d39d487b3f29b75d85fbed0411baf158c65eb5de))
- **cli**: nvs code calls and reach take several methods ([`3d11d542`](https://github.com/novis-lang/novis/commit/3d11d542dba3472f7fcfe55065b0e224a47e6ef2))
- **cli**: nvs code loads, checks by content and saves the editor's index file ([`87704784`](https://github.com/novis-lang/novis/commit/87704784c8d4d21085846e9c025f9e8d05335558))
- **cli**: nvs reload reloads every server of a data folder and exits 0, 1 or 2 ([`57295046`](https://github.com/novis-lang/novis/commit/5729504620be6cade547fbdbe0c033fb174535a5))
- **cli**: run, test and serve take a hidden --no-in-place, and nv suite --no-in-place-too runs a suite both ways ([`bdb63ad3`](https://github.com/novis-lang/novis/commit/bdb63ad386024eb9dfaa7f0509e2d5ba3d7b54f8))
- **codegen**: an object's inline release is bounded by the revoked flag ([`7c396b8c`](https://github.com/novis-lang/novis/commit/7c396b8c1f3f08247d812f8c29c4d1948dbe00e2))
- **codegen**: every use of a revoked object throws, and the check is compiled only where it may be revocable ([`81702801`](https://github.com/novis-lang/novis/commit/8170280181962f9fface1d337970114ba5a9b498))
- **codegen**: revoke() and isRevoked() run the runtime's functions, written or by name ([`18fcb978`](https://github.com/novis-lang/novis/commit/18fcb9781c30b8a129ec1e3b7ac02d476fb654b3))
- **config**: a [[restrict]] table is read from the application's and each package's package.toml ([`ffbc01c7`](https://github.com/novis-lang/novis/commit/ffbc01c73925e9fed950a9a63d12bcf3df1f7a08))
- **debug**: a recorded request counts the copies it made at each kept-copy site ([`191df1eb`](https://github.com/novis-lang/novis/commit/191df1eb68958cf1761ab6a13a67839a477e0c0d))
- **debug**: the viewer lists a request's copy sites, the most copied first, with their help ([`cbb0bbfa`](https://github.com/novis-lang/novis/commit/cbb0bbfaad69141d370de112c217245326c70f63))
- **forms**: a form only an edit can make faster is W1034 with its fast form as an alternative ([`a77c9f24`](https://github.com/novis-lang/novis/commit/a77c9f24b2d4293fc1da4724ebe332017d47f235))
- **ir**: `.=` on a property or static property is lent to its append by the ownership pass ([`179ba0c5`](https://github.com/novis-lang/novis/commit/179ba0c5beafea2fbfb757ba501f87dcb3d65d48))
- **ir**: a caught conversion that assigns null compiles as the conversion that returns null ([`54478254`](https://github.com/novis-lang/novis/commit/54478254ef7d54bb23a72edd073c010f4ba8d469))
- **ir**: a comparator that compares one expression of each side compiles as by ([`fca242a5`](https://github.com/novis-lang/novis/commit/fca242a50ed2f720d9c69fe0f0681ba8a2deda2f))
- **ir**: a debug build poisons a lent property and traps a read of it ([`3dea4f02`](https://github.com/novis-lang/novis/commit/3dea4f024effddd726794bc5b521eb3f8d6ad523))
- **ir**: a filter that tests contains against a captured array compiles as diff or intersect ([`3364b554`](https://github.com/novis-lang/novis/commit/3364b55414f917c3864a8f767bbc50750a8b7f94))
- **ir**: a first, firstKey or any of a filter whose callback is proven compiles as find, findKey or any ([`632a416c`](https://github.com/novis-lang/novis/commit/632a416c064e476bdf8aa5041dbbda31a24b4a11))
- **ir**: a generator's resume takes its parked locals, and every loop body reaches the ownership pass ([`1a7338e8`](https://github.com/novis-lang/novis/commit/1a7338e8ab8496f30165efa9ff69927c5cfedcbc))
- **ir**: a join and a literal's first spread take the local they open with ([`bc590aaa`](https://github.com/novis-lang/novis/commit/bc590aaaefef3b2de94235015ad0a5d72101aa85))
- **ir**: a keyed foreach runs over a Core\ObjectMap and a user KeyedIterable ([`483a0a68`](https://github.com/novis-lang/novis/commit/483a0a68fc12ec88d23924867de20b41e726d742))
- **ir**: a local a catch reads is lent to a known Novis callee's lent body ([`f7472189`](https://github.com/novis-lang/novis/commit/f747218948813dd4e48ad6042be97044454e27b8))
- **ir**: a loop over keys, values or a range walks without a list, and an unread key is not made ([`55fccabb`](https://github.com/novis-lang/novis/commit/55fccabbe85a7940b26e6d648ff48e069de6b923))
- **ir**: a method call with one body at or below its receiver's class is direct ([`070c4517`](https://github.com/novis-lang/novis/commit/070c451772e8915c167b959b640eae864dc690a7))
- **ir**: a null test of a match and a count or first of keys or values compile as their fast forms ([`7851ecd0`](https://github.com/novis-lang/novis/commit/7851ecd0d72a186ea01e0b83535980a1eb51f50a))
- **ir**: a property replaced by a known Novis callee's result is lent to its lent body ([`d091beec`](https://github.com/novis-lang/novis/commit/d091beec4f7c18a0cec521e4e09c82d8efecba50))
- **ir**: a second holder is released at its last use, and a loop that writes only its own entry walks its variable ([`af0e518f`](https://github.com/novis-lang/novis/commit/af0e518f1ee385fb651ee1e4c9af89bab29c887f))
- **ir**: a static:: call of a method no class overrides is a direct call ([`ef06d797`](https://github.com/novis-lang/novis/commit/ef06d79700af5eaff0365e49c347304eb3f92a5b))
- **ir**: a static::NAME no class declares again is its constant ([`c35f5b81`](https://github.com/novis-lang/novis/commit/c35f5b817b1cdced616f257dde5912ec8a433a77))
- **ir**: an array element a statement replaces is lent to an owning Core member ([`4fe6079b`](https://github.com/novis-lang/novis/commit/4fe6079bed668e5218cf4fbaf8a8c99c3ae06f3b))
- **ir**: an array literal whose keys are all different literals is built in one step ([`ee8e527a`](https://github.com/novis-lang/novis/commit/ee8e527a8b6877488ea3933c33e193730667f2b6))
- **ir**: each function's effect summary covers its callees, solved over the call graph ([`ebb8197b`](https://github.com/novis-lang/novis/commit/ebb8197b74f6763b2a898c37e9da4487877c5e58))
- **ir**: each instruction states its effects, and a property slot is lent to an owning member ([`9154c507`](https://github.com/novis-lang/novis/commit/9154c507b6d55ad517b787889c324d5daa416023))
- **ir**: one ownership pass decides every move from the IR ([`437b803b`](https://github.com/novis-lang/novis/commit/437b803bc198c18246c706aa45133fe7ebc5578c))
- **ir**: one table of cheaper forms, with the rule and the test that counts its cases ([`5c52826a`](https://github.com/novis-lang/novis/commit/5c52826a06e25747d3158fc67c043caa487104bd))
- **ir**: the ownership pass lends a guarded or `lateinit` element-write root ([`6ffbaf62`](https://github.com/novis-lang/novis/commit/6ffbaf6224476409bdcf068f33f731c5f0877868))
- **ir**: the ownership pass lends a plain slot to a nested element write and a nested `.=` ([`c768561b`](https://github.com/novis-lang/novis/commit/c768561b242fbe20042435c6a38e11fa27cc1d4d))
- **ir**: the ownership pass lends a plain slot to a one-level element write ([`cffcc132`](https://github.com/novis-lang/novis/commit/cffcc132672f7f2affc0ee7d10fd64a59c15cfc2))
- **ir**: the ownership pass records every copy it keeps, and a unit carries the table ([`5cbfb182`](https://github.com/novis-lang/novis/commit/5cbfb1822df2d502015cc65a8dfd8181ff42ca57))
- **lsp**: a Core stub documents its members with @param, @return and @throws ([`31c0a117`](https://github.com/novis-lang/novis/commit/31c0a117ffd2603278aa4deed97fd598f529dd71))
- **lsp**: a Core\Router\Target call completes, hovers and finds its route like a link ([`dbb1e4bf`](https://github.com/novis-lang/novis/commit/dbb1e4bf346ef8e8ee623e7377942028cede2100))
- **lsp**: a bare callable or mixed parameter is offered the type every caller passes ([`bdf22372`](https://github.com/novis-lang/novis/commit/bdf22372fe4f35a88231026bd17ff2e08cf5d8fd))
- **lsp**: a content-checked load of the index file answers as a cold build ([`deffd3d2`](https://github.com/novis-lang/novis/commit/deffd3d2d35df369988fc4ab324713687b28276b))
- **lsp**: a hover on Revocable, revoke() and isRevoked() shows its card ([`ad12cfbb`](https://github.com/novis-lang/novis/commit/ad12cfbbb75d4aa61c404b0890c47a66b48bf128))
- **lsp**: a key in any object literal at a shape type shows the doc of its shape field ([`24fdde95`](https://github.com/novis-lang/novis/commit/24fdde95fbcb378cf293dd0eaa5f0a9ff05acafa))
- **lsp**: a line where a recorded request copied a value shows its count and its help ([`c6e9bc8e`](https://github.com/novis-lang/novis/commit/c6e9bc8ecc2b401999597745ed468bf60d80f74f))
- **lsp**: a property path completes, explains and jumps through @key and @value ([`5de977ff`](https://github.com/novis-lang/novis/commit/5de977ffb62cb16e530d5e0bc8ad1b3cdb73d65e))
- **lsp**: a string at a property<static> field of an attribute completes and jumps to the property ([`67e6cfcd`](https://github.com/novis-lang/novis/commit/67e6cfcd34132c48374885cbf0e1f2f106ad7e43))
- **lsp**: a userland attribute's payload completes its shape's fields and allowed values ([`ed441259`](https://github.com/novis-lang/novis/commit/ed441259577623b98255f9c032a980859920b278))
- **lsp**: an edit's re-index shows a progress run, and lsp-start measures memory ([`36615c96`](https://github.com/novis-lang/novis/commit/36615c9658d8bfd8e565e497ea374ac0f10b8148))
- **lsp**: the editor offers at #[ only the attribute declarations that fit, and shows each key's doc ([`9b154d39`](https://github.com/novis-lang/novis/commit/9b154d39c46ca600414f3e661b47c48e9b018dae))
- **lsp**: the editor shows W1032 and W1033 and offers each fix as a code action ([`7e4e36d8`](https://github.com/novis-lang/novis/commit/7e4e36d85fdd6ae4f27d57c3724af62cb035d361))
- **lsp**: the editor shows a restricted use, its rule, its fix, its hover and its completion ([`618bf682`](https://github.com/novis-lang/novis/commit/618bf6827d8c0a0d8a5811bd8be73bfcc324ffa0))
- **lsp**: the recorded lens counts HTTP, cache, session and file calls by line and names their kind ([`707ccd67`](https://github.com/novis-lang/novis/commit/707ccd67bd24bdc99114a4326818743260d24012))
- **mutate**: a log call's arguments and a thrown exception's message make no mutant ([`04e37561`](https://github.com/novis-lang/novis/commit/04e37561f723077e6b3483779dc84eabf55727cb))
- **mutate**: a mutation run compiles the program once, with every mutant behind one switch ([`c394b68d`](https://github.com/novis-lang/novis/commit/c394b68d6bead7f45a36361b0e596d3bc873b567))
- **nv**: bun nv close --goal runs a goal's end check in about three minutes ([`b3721460`](https://github.com/novis-lang/novis/commit/b37214606cd1a6db9e7eed99d40bf777d40821e8))
- **nv**: proofs --goal and --since judge the features a goal's work reaches ([`c01ab405`](https://github.com/novis-lang/novis/commit/c01ab405c0e523534b0c0260b58f64371f391f96))
- **nv**: serve-mem measures memory and threads across compiler panics ([`dda46734`](https://github.com/novis-lang/novis/commit/dda4673469c8fef5126c0d450e70ae23f2c4309a))
- **nv**: serve-mem measures memory per recompile and counts answers under keep-alive load while the source is edited ([`ae2513b4`](https://github.com/novis-lang/novis/commit/ae2513b436a2bf2fc0d5e74fa520287b06bcbe8b))
- **nv**: serve-mem sets the copy's memory limit and keeps the server's log ([`ea9a5527`](https://github.com/novis-lang/novis/commit/ea9a552757bb8cec3df6c6ac31f31644ad4646cd))
- **pkg**: nvs pkg api lists a package's restrictions and nvs pkg diff calls a new one a break ([`a9e9f9f9`](https://github.com/novis-lang/novis/commit/a9e9f9f96fa10a7d9f5c594bac8bcfddbf929736))
- **proofs**: Reviewed is a feature proof, and the website stale guard runs review ([`60a2bfc8`](https://github.com/novis-lang/novis/commit/60a2bfc89b72d6822abbabd8f6ebc5573fc26274))
- **proofs**: the perf ledger keeps only the records a reader uses ([`049daebf`](https://github.com/novis-lang/novis/commit/049daebf4a16c740c95e3d920d60d0b19472cee1))
- **reflect**: ClassInfo::parent names the class a described class extends ([`309a58e6`](https://github.com/novis-lang/novis/commit/309a58e6f10aa9ca53b82269a583d5151ad2d588))
- **reflect**: a reflective act on a restricted member outside its allowed places throws ([`81ff7023`](https://github.com/novis-lang/novis/commit/81ff702318e5442123b023e7d2bf6ad871dbcc50))
- **release**: the release notes start with the change entries, and a release moves them out ([`482eb9e3`](https://github.com/novis-lang/novis/commit/482eb9e3928ef0d4c77833835493c341af1f3078))
- **rereads**: a second read of one cache key, query or file path is W1035 ([`930a1dec`](https://github.com/novis-lang/novis/commit/930a1dec6642672ee14184c08e04066eb6511ed3))
- **runtime**: a Core member can own its subject through nvs_helper!'s check and apply form ([`729cb594`](https://github.com/novis-lang/novis/commit/729cb594bffc52b8f802f4f69cbee59f02e35c32))
- **runtime**: a Core\Html::later slot reads the request it belongs to, and a body read there throws ([`df66796b`](https://github.com/novis-lang/novis/commit/df66796b7aeae95bc2d40f9815247acaeb0b56f0))
- **runtime**: a list has room at both ends, and a map knows its first live entry ([`cd5e776f`](https://github.com/novis-lang/novis/commit/cd5e776fbc9f595380e935fb5a5a409e05fc087d))
- **runtime**: a run-time path and Core\Reflect::steps take @key and @value ([`fa63365d`](https://github.com/novis-lang/novis/commit/fa63365df3b4d6dcef9ebeee4dccd6b5db19da1b))
- **runtime**: a sole string drops its front without moving the rest ([`d7b3e5ea`](https://github.com/novis-lang/novis/commit/d7b3e5ea8ab6ab10c20cdd55a196c9e05b33c5ea))
- **runtime**: an object carries a revoked flag in its count word, and revoke keeps its first site ([`a03baee8`](https://github.com/novis-lang/novis/commit/a03baee8d404a1c43637afbbf2af37575c6b0805))
- **scaling**: a run ladder with rounds is judged by the difference of half and all of its rounds ([`0285ab2c`](https://github.com/novis-lang/novis/commit/0285ab2c5a0966f386ba9d879d37654f125575ce))
- **serve**: a reload through the endpoint checks now, waits for its compiles and replies ([`8590f6cb`](https://github.com/novis-lang/novis/commit/8590f6cb0a02a42acdd91b5b30f1b310cb9f6a42))
- **serve**: a swapped or broken program is one log record and one reload outcome with its counts ([`f24fe19a`](https://github.com/novis-lang/novis/commit/f24fe19ae2a2ef96b776298abe8ebcdfba2fd740))
- **serve**: each nvs serve opens a private reload endpoint in its data folder's run/ ([`0439a220`](https://github.com/novis-lang/novis/commit/0439a2202fef475727320702b96b33445554aaa8))
- **server**: a request body that arrived with its head reaches the program with no park ([`a545d6a0`](https://github.com/novis-lang/novis/commit/a545d6a01ef031525aa2545c55477345fc3e5cd6))
- **session**: Core\Csrf and Core\Passkey open the session on first use and name no start ([`a30e4aad`](https://github.com/novis-lang/novis/commit/a30e4aad76173a87969168297810cef16f94086d))
- **session**: a session is kept and written back per key on both stores ([`bd25be9d`](https://github.com/novis-lang/novis/commit/bd25be9d6615dd8777f00c609595b285de24ee31))
- **session**: both stores keep each value's lifetime, two clocks and a short token ([`6ea7ba22`](https://github.com/novis-lang/novis/commit/6ea7ba2275a83dab93fcdd23cd5822bb10df68fd))
- **session**: the session opens on its first use and every write states its lifetime ([`471783bb`](https://github.com/novis-lang/novis/commit/471783bbb7cdd9ce9aeea5423e337b66d57a8de8))
- **site**: a Configuration, CLI or Types page shows each feature's changelog ([`0c4a1d8c`](https://github.com/novis-lang/novis/commit/0c4a1d8c38adbdb0d80eb77eb5da13dbee577f97))
- **site**: a feature added, removed or changed since the snapshot needs an entry in changes.json ([`694602d6`](https://github.com/novis-lang/novis/commit/694602d6b263083e7010aa94b227b0fca3b915f8))
- **site**: a feature's covering tests are in its page hash, and its about.md and help card are stamped ([`3317b913`](https://github.com/novis-lang/novis/commit/3317b9137b41b4120499424aba9a778378c3dc9d))
- **site**: a tip box has a rainbow border in the six site tones, a subtle ground and a blue title ([`56a2fd54`](https://github.com/novis-lang/novis/commit/56a2fd5417ee6fdfb83d58e424aacc11f7c68d4a))
- **site**: every text a user reads has a key and a hash, and a changed one needs a review stamp ([`94311314`](https://github.com/novis-lang/novis/commit/94311314567c32ec0e4a2fabcd749a7f2a50a1d9))
- **site**: the home page links the comparison above the walkthroughs, with the two things only Novis and PHP do ([`e3d5e59a`](https://github.com/novis-lang/novis/commit/e3d5e59ab3487020bb8591a7f9829cbbd8fb982f))
- **site**: the website stale guard runs the changes part ([`9ac03900`](https://github.com/novis-lang/novis/commit/9ac03900041e4707ef88a098c2af8b9571bc28ed))
- …and 44 more, in the full changes below.

#### Fixes

- **apps**: chat's signed-in test browser sends the short session cookie with the identifier ([`b43ff609`](https://github.com/novis-lang/novis/commit/b43ff6098037ece480911c1aa53a792546a6e1ac))
- **apps**: the registry's test browser keeps every cookie a response sets, both session cookies too ([`8d945cbe`](https://github.com/novis-lang/novis/commit/8d945cbeb21f2d6886f443d90ff0884c74c4df98))
- **bench-compare**: the parallel row grants Novis no setting, because its default runs a script in the app folder ([`10463e08`](https://github.com/novis-lang/novis/commit/10463e08d1f883b8454944a8df71524021142d74))
- **ci**: a green push to main publishes the dev image again ([`64a1e129`](https://github.com/novis-lang/novis/commit/64a1e12999879c4fbc89cc56f8d6f2269a03b58a))
- **cli**: a compile that panics is a failed compile for its content ([`8d54b620`](https://github.com/novis-lang/novis/commit/8d54b62014ffaffaf191a9d5a9af45d801ae8c2b))
- **codegen**: a finished unit frees its JIT module and keeps only its pages ([`f05b7b44`](https://github.com/novis-lang/novis/commit/f05b7b447234a8851f212a5cc49224dff4f7ef85))
- **codegen**: a unit whose code generation fails or panics frees its pages ([`eff7d8fa`](https://github.com/novis-lang/novis/commit/eff7d8faf0530200c7413735b57fe974b2c5b764))
- **deps**: the fuzz lock has cranelift 0.137.2 and wasmtime 50.0.2, as the workspace does ([`6093d021`](https://github.com/novis-lang/novis/commit/6093d02168d121da6ebb74dcb36ca5a4aee8e190))
- **deps**: wasmtime is 50.0.2 and cranelift 0.137.2, past RUSTSEC-2026-0566 to -0573 ([`eb5c02e9`](https://github.com/novis-lang/novis/commit/eb5c02e983f0951f59c598c89c738cac05cf09c3))
- **docs**: the goal-end gates are green but for the perf records ([`47a4f3af`](https://github.com/novis-lang/novis/commit/47a4f3af2a2d19abe14d456fb40c83f51c6ccc38))
- **examples**: `Storage::delete`'s cleanup example reads back only its own keys ([`c1e505db`](https://github.com/novis-lang/novis/commit/c1e505db3d6da52faa23f45080462fcf23f4b390))
- **footprint**: a footprint log's own allocations are in no count, from the first line of nvs ([`c7d57c34`](https://github.com/novis-lang/novis/commit/c7d57c34705f4b3208f5647577d53fa0a778129d))
- **gate**: the revoke primitives deny a panic, and three tests count what the chain added ([`f4403813`](https://github.com/novis-lang/novis/commit/f4403813094973646477c0c183c7e564623d19f6))
- **goals**: the plan and less-work checks name each test as bun prints it ([`3f4a82c8`](https://github.com/novis-lang/novis/commit/3f4a82c8a1fd63b5e0dc60c37cbb23584254e040))
- **http**: a test request reads a file part within the request's memory limit ([`0d84d303`](https://github.com/novis-lang/novis/commit/0d84d303ea7f74eb3e4fde9a6cff22946a274aaf))
- **ir**: `is Iterable` and `is KeyedIterable` hold for the Core classes the checker reads as one ([`438e9c44`](https://github.com/novis-lang/novis/commit/438e9c44af256cdf6b47a7d9ff5b552d5b50547c))
- **ir**: a generator reads its called class from its state object ([`160d5069`](https://github.com/novis-lang/novis/commit/160d506950a2568b985d9aa150dbf54ce0b600f3))
- **ir**: a getter read owns its value, and a program with doubles calls every method virtually ([`cde817c1`](https://github.com/novis-lang/novis/commit/cde817c1538a16b29943e15a51fd8b96a107854f))
- **ir**: a join led by a string consumes that string and appends onto it ([`668d5f1c`](https://github.com/novis-lang/novis/commit/668d5f1c4e8cda512a64bae21154f8eb4a8c9549))
- **ir**: a loop that reassigns a local, and a call with a later argument that can fail, move it ([`d58f7224`](https://github.com/novis-lang/novis/commit/d58f7224eb984bf2880cf6501c690fb760a611c0))
- **ir**: an element `unset` holds its root across a guard, and the ownership pass lends a plain root ([`ed5e121c`](https://github.com/novis-lang/novis/commit/ed5e121c61935e2c4e70bf247f7940a01ad1d363))
- **ir**: the called class is loaded right after the receiver is defined ([`16aeb27d`](https://github.com/novis-lang/novis/commit/16aeb27d5adca81a5b8eeca704253ec0fac94767))
- **json**: the constructor's door into compiled code is constructor_of, and its row says who typed it ([`9c62bc7f`](https://github.com/novis-lang/novis/commit/9c62bc7fe37fc33e7c1cd1dff217304f5780b891))
- **kit**: a DONE claim rewrites last-sweep.md in either sweep mode ([`3fea85e8`](https://github.com/novis-lang/novis/commit/3fea85e8042cc51a768b646685da4be7ac116aaa))
- **kit**: a check id names one check, and a close leaves checks to DONE ([`074512e4`](https://github.com/novis-lang/novis/commit/074512e442808c979ed5096d0f6ddf965368b8ad))
- **lsp**: a cold index plans no entry ahead whose program's plan still runs ([`909455e4`](https://github.com/novis-lang/novis/commit/909455e4aba4deac9866893fba1802ec3e586fcd))
- **lsp**: a worker frees its allocator's cached blocks before its thread ends ([`edb767b4`](https://github.com/novis-lang/novis/commit/edb767b46f449ba07c8e2fac0a10188366c52360))
- **lsp**: an open document reads the output the index stored for its graph ([`b78c7b21`](https://github.com/novis-lang/novis/commit/b78c7b215192d317b508fa322d7759ccc7398fa2))
- **nv**: a red app test run prints the tests that failed, not its last lines ([`74495519`](https://github.com/novis-lang/novis/commit/74495519c705470d07289653c5bd858b1375e88d))
- **nv**: a red differential suite run saves its whole output and names its failing cases ([`d48e25fc`](https://github.com/novis-lang/novis/commit/d48e25fc13b476fe7074d944a235e67aee33f2ec))
- **nv**: a sweep empties the discard pool after its covws build ([`aa61ff87`](https://github.com/novis-lang/novis/commit/aa61ff870947670507ba026a1e04de80d1a1835e))
- **nv**: ci --push merges origin's new commits, and a push it cannot make pauses the loop ([`23312c6b`](https://github.com/novis-lang/novis/commit/23312c6bb7cadd37d6afd957a44f851ddeef16a6))
- **nv**: site --roadmap and its retire hook sort the themes by chain order, so a goal end's push keeps the order green ([`b6599884`](https://github.com/novis-lang/novis/commit/b6599884227810d134ed1c49361b70fc89ada307))
- **nv**: start-cost counts with the pipeline's debug build, never a hand build ([`67bda0c8`](https://github.com/novis-lang/novis/commit/67bda0c8c09debd26f61dc1092bf602a78a6b385))
- **nv**: the sweep's cargo queries stop inside the hook's timeout ([`ac8eb6c8`](https://github.com/novis-lang/novis/commit/ac8eb6c878f8e9aadaadb22ca9ec3c5bbc003514))
- **proofs**: a proof: test program reads its directory's nvs.toml ([`f331b121`](https://github.com/novis-lang/novis/commit/f331b121b1cb2615e3d1907f77ce94b85361a5fb))
- **registry**: the backup tests write their copies whatever another test copied ([`4ea75226`](https://github.com/novis-lang/novis/commit/4ea7522647f775a0a4a29cf7957ff0277b4cc443))
- **rereads**: a file handle, a process or another cache class between two reads stops W1035 ([`536c8551`](https://github.com/novis-lang/novis/commit/536c8551f826a63d46c1f7c317831f8b6d560490))
- **runtime**: a child's context box is freed inside its tree's turn ([`52839b8e`](https://github.com/novis-lang/novis/commit/52839b8e9103add01ac14190cd24d85e14705094))
- **runtime**: a dump of an ObjectMap or ObjectSet keyed by string or int shows its keys ([`e66698da`](https://github.com/novis-lang/novis/commit/e66698da29e07e98f2c9157fceda9144171d42a1))
- **runtime**: an immortal string's handle may read its payload ([`4c82a240`](https://github.com/novis-lang/novis/commit/4c82a2409afc7638fb840aa4b4288097ccad0fbd))
- **runtime**: an owning member's borrowed entry holds its subject before the callbacks run ([`6e3f5185`](https://github.com/novis-lang/novis/commit/6e3f51856b0507dced4d09e5df1828a07e6be0a6))
- **runtime**: echo checks a string's UTF-8 at the sink again ([`2b7fafda`](https://github.com/novis-lang/novis/commit/2b7fafda84ca3c9c1fea66b78cb67dc03f011321))
- **runtime**: one ASCII byte of text is a shared immortal string ([`23a4aa7a`](https://github.com/novis-lang/novis/commit/23a4aa7a254d85ceed826862274613cecd1fcf1c))
- **runtime**: the lent and owned array primitives and the lend trap deny a panic in their bodies ([`e30622eb`](https://github.com/novis-lang/novis/commit/e30622ebce998df9db1fa74a6297278cddfce76d))
- **server**: a served hello request makes 25 allocations on every platform, and each finds its row ([`a4dcfc92`](https://github.com/novis-lang/novis/commit/a4dcfc929e0769724cbfbc45a5dc963d7ecdcec1))
- **server**: an unknown host from this machine is a logged 421 in development, and development_hosts admits a proxy ([`5c0aad1f`](https://github.com/novis-lang/novis/commit/5c0aad1f11e5cfd71be7e34b2a9bc98d7fa1b6a9))
- **server**: the development host check is formatted, rendered and has its search questions ([`17769d00`](https://github.com/novis-lang/novis/commit/17769d00688d2d3e01ffe78f22acc4506fe147e4))
- **session**: a Core\Html::later slot reads the request's session, and opens it on its first use there ([`5c3f087e`](https://github.com/novis-lang/novis/commit/5c3f087ed9dd06c1967122750621cfb71fab5721))
- **site**: `Storage::delete`'s page questions are stamped for its edited example ([`7a419a1d`](https://github.com/novis-lang/novis/commit/7a419a1d02a3aa4cf30aaf4f026137f151b1d044))
- **site**: roadmap themes follow the chain, with request work after recompile-leaks and lsp-memory ([`c9a7959a`](https://github.com/novis-lang/novis/commit/c9a7959a689a0b2d8bf903c26caa28e2ea15c6e6))
- **stdlib**: Core\Arr::mapKeys holds one copy of each distinct key it names ([`bf7a4115`](https://github.com/novis-lang/novis/commit/bf7a41159881fe663ff77c573090641bf9451915))
- **stdlib**: Core\Ast has a class for the attribute declaration node ([`fa0e6ea7`](https://github.com/novis-lang/novis/commit/fa0e6ea768a858b5020861d677bc5c470f9abd12))
- **stdlib**: File::readLine keeps its buffer and reads a long line a whole block at a time ([`9a52242a`](https://github.com/novis-lang/novis/commit/9a52242aba7fa1ade1307db32a8b0601d45595f9))
- **stdlib**: RunResult, LogRecord and SentMail have capability and extension rows ([`d09b02d7`](https://github.com/novis-lang/novis/commit/d09b02d79503b0c8cf292474284bd80349863a39))
- **stdlib**: a call to a member's owning entry is traced under the member's name ([`aabba46a`](https://github.com/novis-lang/novis/commit/aabba46a3e1ab248bbd16b256e21896a5dd1db91))
- **stdlib**: a string position walks only to itself, from whichever end it counts ([`51ba0c4b`](https://github.com/novis-lang/novis/commit/51ba0c4bf65cfe6d3dcd7501ce8f9480e684b2d4))
- **stdlib**: padStart and padEnd throw when the allocator cannot hold their run ([`ecc6d5ab`](https://github.com/novis-lang/novis/commit/ecc6d5abd994756b1707f0ef030e1a9aa4a9f242))
- **stdlib**: the XML source test builds the class descriptors before it measures a request ([`e5a100b1`](https://github.com/novis-lang/novis/commit/e5a100b18f762d06595ed3e0d8c76f7aec15d4fa))
- **stdlib**: the strings-in-place gate is green ([`0e634e80`](https://github.com/novis-lang/novis/commit/0e634e80c20df58bf1ba4c7dd1528c5850b22273))
- **test**: Core\Test\LogRecord::fields keeps the order the fields were written in ([`f27de799`](https://github.com/novis-lang/novis/commit/f27de79971cc43aa29f41c3a223daf4dd7215a33))
- **test**: a method reference passed as a value finds its route under nvs test ([`3304eedd`](https://github.com/novis-lang/novis/commit/3304eeddb9d9552f68eccf3214b7847e11643040))
- **test**: four gate checks read the tree as it is now written ([`cbcfc89e`](https://github.com/novis-lang/novis/commit/cbcfc89ee3e0ced51c84c968e6e74336aad52d25))
- **test**: the matrix readers and the component cache pass the goal's gate ([`1d5c5195`](https://github.com/novis-lang/novis/commit/1d5c5195a4b955ed7c5e6f7de8ffd2f46be8ecad))
- **test**: the new Core\Test classes say what their slots hold and the unit tests know them ([`cae95007`](https://github.com/novis-lang/novis/commit/cae95007e41610bce762c62826918e084fb9a3a2))
- **test**: the reload command tests use a data folder whose endpoint fits a macOS socket path ([`fd7f0cd1`](https://github.com/novis-lang/novis/commit/fd7f0cd171eb56b8ded6fb20d94b29c8e9d077fe))
- **tests**: the suites match the attribute declarations, and two tests no longer race ([`ea956ecb`](https://github.com/novis-lang/novis/commit/ea956ecb3a423a2fe14bee3ad1b2c953171845ad))
- **time**: a written zone name is looked up as Zone::of looks it up, case ignored ([`dd0d61a2`](https://github.com/novis-lang/novis/commit/dd0d61a242109c16306d5241f5bfbcacbf701e22))
- **types**: `is property<T>`, `is propertyPath<T>` and `is string<K>` are E0867 and no longer crash lowering ([`fb1025ac`](https://github.com/novis-lang/novis/commit/fb1025ac37087f28c05dc51f6f7fdc1d3dbf2c3b))
- **types**: a call or property access through mixed is held to a restriction ([`4a57b10d`](https://github.com/novis-lang/novis/commit/4a57b10d17f72fb7f9361c4b0d0de92822336883))
- **types**: a call through a native class or interface stays virtual ([`5ad76267`](https://github.com/novis-lang/novis/commit/5ad76267b5585b0eb308698774fcba02e5a6d1ac))
- **types**: a keyed property access is a use of every property its key may name ([`981359cf`](https://github.com/novis-lang/novis/commit/981359cfb41fe42f56393d89fb1f47b7d91378a7))
- **types**: a literal in an attribute payload keeps the single-value type its field names ([`4708c293`](https://github.com/novis-lang/novis/commit/4708c2935a9b72d072d8caf7d59562f60ef6a91c))
- **types**: a restriction's error names its manifest relative to the project ([`ec80faf6`](https://github.com/novis-lang/novis/commit/ec80faf6f48a55b5c53afc6dabd87e536c66a69b))
- **types**: a retrieval of an inherited method reads the declaration its parent wrote ([`f8c7d5ee`](https://github.com/novis-lang/novis/commit/f8c7d5ee758e5f3c2658f427907dffc4c73bc535))
- **types**: a second #[Json\Field] on one property is E0763 alone ([`f632eefe`](https://github.com/novis-lang/novis/commit/f632eefe611cacce1e3ba894a1b9307216025e43))
- **types**: a secret passed to setShortLived or setLongLived does not compile ([`50244a84`](https://github.com/novis-lang/novis/commit/50244a8447a87c3e713dfeec9d26a9afc4c0484b))
- **types**: a tainted map key and a two-argument interface get help that names them ([`26d8821b`](https://github.com/novis-lang/novis/commit/26d8821bc2ac0f836f1dda24e0220c6ab9ff8975))
- **types**: an attribute declaration lowers and autoloads, and stage 3's nine cases are green ([`ce5c1663`](https://github.com/novis-lang/novis/commit/ce5c1663c36704a187914eefcdda6624d018bd05))
- **types**: the attribute diagnostics name declarations, never shapes or aliases ([`2542b753`](https://github.com/novis-lang/novis/commit/2542b753017575e9bc3b45ddcc5dd293a2bb5988))
- **vscode**: the Test Explorer lists and runs a project folder as one program ([`f00b7e7d`](https://github.com/novis-lang/novis/commit/f00b7e7d3e1a416ebe4d063bd323579d31c3fc0e))

#### Performance

- **attributes**: the route-target bench has its budget share, and the types and attributes chapters are measured again ([`3255b345`](https://github.com/novis-lang/novis/commit/3255b34541f0e9a65881f0d0ea7847265aa46e31))
- **bench**: ObjectMap and ObjectSet benches measure a string-keyed map and a loop start ([`dc86057c`](https://github.com/novis-lang/novis/commit/dc86057cc0f9afc034b9f5b885074b83538ee86b))
- **bench**: a keyed map loop is measured beside an array loop ([`271663e6`](https://github.com/novis-lang/novis/commit/271663e6700cb16e9f47183bd36b4ed20519b30c))
- **bench**: a loop start over an ObjectMap or ObjectSet is flat in the collection's size, at seven allocations ([`fe4baee1`](https://github.com/novis-lang/novis/commit/fe4baee1db5f6e290847acdb2a62de1c0dbc0e42))
- **bench**: the ObjectMap, ObjectSet and Heap records are measured on the keyed stores and the shared loop ([`d137a713`](https://github.com/novis-lang/novis/commit/d137a713bf19a1cdebb94d1bcd48797bc80503fc))
- **bench**: the comparison's cases and feature rows are recorded again at 44aad66b90 ([`fe890525`](https://github.com/novis-lang/novis/commit/fe89052504176f744a810d94a668da4cb3a8c813))
- **callable**: a Core\Arr callback the checker proved is called without the check of each call ([`762c7202`](https://github.com/novis-lang/novis/commit/762c720290ab9ac29407f57dd09d051d4eacb0be))
- **cli**: a cold run compiles its artifact's object on a scoped thread ([`73d88d37`](https://github.com/novis-lang/novis/commit/73d88d3766e9ab36b9d86e351c575a2d3d545b37))
- **cli**: an artifact is written without a sync, and a torn one is deleted ([`1f84d10f`](https://github.com/novis-lang/novis/commit/1f84d10fde9745624f1774c0adbbd727c6b242df))
- **cli**: nvs run starts its revalidation thread with the first compiled path ([`722cdbc0`](https://github.com/novis-lang/novis/commit/722cdbc00159c351b3c7e7afa0e646939fe53688))
- **cli**: one start is counted by phase, and bun nv start-cost measures it ([`33f3dfb6`](https://github.com/novis-lang/novis/commit/33f3dfb622c104af16f780e2ee8010fdc89c2c50))
- **codegen**: a release that leaves the count above zero is inline ([`a9eedffe`](https://github.com/novis-lang/novis/commit/a9eedffeaa465fff076706de77b82449ea3ac688))
- **codegen**: a scalar test, a widening, a string `==` and a class test answer inline ([`32223460`](https://github.com/novis-lang/novis/commit/32223460f4a99d041b842fecce3c8f742b93cec2))
- **config**: a configuration file is parsed once ([`20662ee5`](https://github.com/novis-lang/novis/commit/20662ee57be69baa65776048b5c4713971b56488))
- **config**: the data folder's nvs.toml is read once per start ([`258fd0a9`](https://github.com/novis-lang/novis/commit/258fd0a9276be4ec6dc52ca2cc78e4d4a30418fc))
- **db**: a MySQL executeMany writes its executes in windows of 64 KiB ([`6b777305`](https://github.com/novis-lang/novis/commit/6b777305fbe84076f4079d1afc9e1d3a052d2584))
- **db**: a MySQL pool reset sends its four commands in one write ([`186cf283`](https://github.com/novis-lang/novis/commit/186cf2834c6a9a7c8df016786505fa2b522592f2))
- **db**: a SQLite pool reset prepares its reads once per connection ([`29e77d4a`](https://github.com/novis-lang/novis/commit/29e77d4a4a0731fd0f0a3349ecca68ac3d04a26e))
- **db**: a block's slow_query threshold is parsed once per snapshot ([`375f114e`](https://github.com/novis-lang/novis/commit/375f114efcf69d32f5b44a939c04d1d3c018999f))
- **db**: a result's rows share one set of keys, built in one row loop ([`f7b2e9ac`](https://github.com/novis-lang/novis/commit/f7b2e9accfd58d6952926f745fedf1b11c00a8fc))
- **ext**: a component's Novis source is shared, not copied ([`0d543a41`](https://github.com/novis-lang/novis/commit/0d543a41e64feac7fc1201007613b0f4f4c4d301))
- **ext**: an extension resolves its imports once, and its cached artifact is checked once ([`cf007e29`](https://github.com/novis-lang/novis/commit/cf007e29b5caeed0860214bd1ae798e0db1c9b1b))
- **hir**: a written name is split into segments in one place, with no copy ([`51cd83bd`](https://github.com/novis-lang/novis/commit/51cd83bdbb395a304f36cb4851bc4cee4b4c0a0e))
- **host**: every TCP stream sends without Nagle's delay ([`07c5438b`](https://github.com/novis-lang/novis/commit/07c5438bcae60d5019bd07daa8e3e5bdc7919522))
- **host**: the slice thread starts with a scheduler's second task ([`0a2cf124`](https://github.com/novis-lang/novis/commit/0a2cf1246df50d102219137dba93df42ec648609))
- **html**: a Markup composition and an escape write their text straight into the result ([`4d6ab125`](https://github.com/novis-lang/novis/commit/4d6ab125f51a838ad260c23321c7e969b38ccec5))
- **http**: a client request with a small held body is one write ([`9c9dd375`](https://github.com/novis-lang/novis/commit/9c9dd37578740f0a360975e57062ec612e7b5b45))
- **image**: wrapped text costs its length, and each shaping plan is compiled once ([`3ee59f2a`](https://github.com/novis-lang/novis/commit/3ee59f2ac005b1a87b700b54db7564f4304202a8))
- **ir**: an element of a local array is lent to an owning call ([`db9e5bed`](https://github.com/novis-lang/novis/commit/db9e5bedb03c56383d92ddd28c0f9d40ddd185d0))
- **json**: a decoded object is constructed from its argument vector, with no second copy ([`a39508bc`](https://github.com/novis-lang/novis/commit/a39508bcac7890cce5363d17d54c798cf9e83f9c))
- **json**: a parse counts its deadline poll in a plain integer, and jsonAs checks its codec once ([`cbd0ccf3`](https://github.com/novis-lang/novis/commit/cbd0ccf37e817bb01e8c739b784938520127294d))
- **json**: a typed decode finds each constructor once and reuses each object's argument vector ([`570645e8`](https://github.com/novis-lang/novis/commit/570645e8fb7301b91b30a12b1547792e2297037a))
- **json**: a typed decode keeps its spare constructors and argument vectors inline ([`264af5f1`](https://github.com/novis-lang/novis/commit/264af5f1d56efa0eb8204a4f29a8b6826ded7521))
- **json**: a typed decode matches a declared key on its bytes, from where the last match left off ([`4d85a34a`](https://github.com/novis-lang/novis/commit/4d85a34a92d625a63943e42d23147120b08c14d7))
- **lsp**: a cold index plans on every worker and checks each body once per graph ([`2322cffa`](https://github.com/novis-lang/novis/commit/2322cffa620fb9b1f888ecbb2e80f4c8d1bbcf95))
- **lsp**: a completion lists the index's types once, off the stored entries ([`c6e361b6`](https://github.com/novis-lang/novis/commit/c6e361b673eb4c8f9716c59277945108556256f5))
- **lsp**: a document resolves its path once, when it opens ([`cdccbac6`](https://github.com/novis-lang/novis/commit/cdccbac6f5e79c5b5f701018f1c7c65a63efae97))
- **lsp**: an analysis checks the bodies of the files it will own and no others ([`b3225828`](https://github.com/novis-lang/novis/commit/b3225828aad2943e35b5d74be511247ad21d69a0))
- **lsp**: every worker reads the server's one parse of each file ([`16e3ae7e`](https://github.com/novis-lang/novis/commit/16e3ae7ee2e321e1cd79df0123d5b168205ed944))
- **lsp**: inlay hints walk only the statements the asked range reaches ([`04303f1e`](https://github.com/novis-lang/novis/commit/04303f1e7d3ca8cc4172dceb2c67ac25775a3514))
- **lsp**: the parse cache resolves each path once until the tree changes ([`682c5f7d`](https://github.com/novis-lang/novis/commit/682c5f7da86ba8b7e64c67187d3090ecc2b5b146))
- **lsp**: the workers split one graph's bodies and check each file once ([`55244b39`](https://github.com/novis-lang/novis/commit/55244b39d3f646f41ea925e227ba26688bcba83e))
- **mutate**: judging mutants lowers the program once per round, not once per mutant ([`5a40aa7f`](https://github.com/novis-lang/novis/commit/5a40aa7f2e98b18a798a955baff7d536404e5d8e))
- **nv**: a case batch is extracted while the next one runs, and recorded in one transaction ([`86b921d4`](https://github.com/novis-lang/novis/commit/86b921d42e6acd8ad4467cff89a96fe18aaab227))
- **nv**: a recorded atom's functions come from one profile process ([`4757d8b1`](https://github.com/novis-lang/novis/commit/4757d8b1c5781d804743cabf337c73aadc60f742))
- **nv**: a recorder makes its compile-cache parent private once ([`f9e8ce63`](https://github.com/novis-lang/novis/commit/f9e8ce63e1c3a5ac77cdab79ccfae48aa82f4d02))
- **nv**: a selection reads the tree once ([`bbaf5c4c`](https://github.com/novis-lang/novis/commit/bbaf5c4c35e00832c064779ecbb55cbe474a215c))
- **nv**: the pre-push checks run side by side and once per tree ([`0747c9ac`](https://github.com/novis-lang/novis/commit/0747c9ac1fdf8a599ccfd87634a5eefa5be2a0e0))
- **nvs-diagnostics**: the code test scans the test text once ([`6262e95c`](https://github.com/novis-lang/novis/commit/6262e95c3ae3aed965802d329ee02fc2573315b3))
- **nvs-ext**: the built-in component tests share compiled components on disk ([`2a3239bb`](https://github.com/novis-lang/novis/commit/2a3239bbd6c29c285db843cd171c1aba9bac6dae))
- **nvs-syntax**: the prefix sweeps share the corpus worker pool ([`a92fc321`](https://github.com/novis-lang/novis/commit/a92fc321cc79752ba0d88ec706f9d066b47fe4be))
- **proofs**: 243 members whose source changed in this gate are measured again ([`e02c9daf`](https://github.com/novis-lang/novis/commit/e02c9daff775ef931fd9a3c189c41ee955d182ba))
- **proofs**: the 129 records the chain made stale are measured from the release binary ([`cde8d52e`](https://github.com/novis-lang/novis/commit/cde8d52ef8f9aa4accdd095b5edcb54316da5b3b))
- **proofs**: the statements and iteration features are measured again, and llms-full.txt matches its sources ([`9507cbb3`](https://github.com/novis-lang/novis/commit/9507cbb39d0f554b8ca3a61f812a6197eb784a78))
- **proofs**: the twelve Session members are measured again on the lent-session source ([`f30c0ebb`](https://github.com/novis-lang/novis/commit/f30c0ebbfd8072a375bb36da45711a55e3d60bc4))
- **queue**: a busy worker claims again without asking the roster ([`4c25a1eb`](https://github.com/novis-lang/novis/commit/4c25a1eb19b4ad6d4facd60b2a27fef78d9ba88e))
- **ratelimit**: a shed entry lives as long as its window ([`18ecf7d7`](https://github.com/novis-lang/novis/commit/18ecf7d789aff0cc66109c18d604e155b6b5827a))
- **reference**: the testing chapter's features are measured again ([`6c26fa89`](https://github.com/novis-lang/novis/commit/6c26fa8963a497ac51ca794010a6abb90e430e03))
- **reflect**: every Core\Reflect member is measured after the parent change ([`ec0d2880`](https://github.com/novis-lang/novis/commit/ec0d28802d9037f668fd9ffe0de5564e9bd8134f))
- **router**: a route's repeated query keys are counted in one pass ([`7af70cb3`](https://github.com/novis-lang/novis/commit/7af70cb3b9c4677cd4c5d6ce2c05b99a3e0d6df0))
- **runtime**: a file's media type is looked up without an allocation ([`eb69110d`](https://github.com/novis-lang/novis/commit/eb69110d9c75558991bf3fae982a81b31f8a96ec))
- **runtime**: a freed graph keeps its first eight waiting containers on the stack ([`9e56258c`](https://github.com/novis-lang/novis/commit/9e56258c0372156ac99b003e4110c16f8f3b0221))
- **runtime**: a spawned task shares its request's tree, deadline and origin ([`b8916acf`](https://github.com/novis-lang/novis/commit/b8916acf8e7bc7e469be107899c4ed3d1ff7ecab))
- **runtime**: a typed array check reads the tags the array was written with ([`ec7eb683`](https://github.com/novis-lang/novis/commit/ec7eb683fb1851c38475f927d7b5bf607341569d))
- **runtime**: an integer key on a hashed array allocates only the key it keeps ([`d32f6b5e`](https://github.com/novis-lang/novis/commit/d32f6b5e657faf99224e4e6aa0675b5d1f19924c))
- **server**: a hello request makes 25 allocations, and each has a row that says why ([`831705be`](https://github.com/novis-lang/novis/commit/831705be88f42c40ea6b6d33afb2f31947a1d259))
- **server**: a small static file is one blocking job, and a 304 opens no file ([`e151bb2b`](https://github.com/novis-lang/novis/commit/e151bb2bc01313b507b8e61bd2105ba3dcfb71c9))
- **server**: steps 3 and 4 look up a remainder once between them ([`37155af1`](https://github.com/novis-lang/novis/commit/37155af12efeed4074150489f4b7d9ac5caca7e0))
- **server**: the door tests the snapshot's debug store flag before it builds a Request ([`ccaaa617`](https://github.com/novis-lang/novis/commit/ccaaa6173e35e739283c2aad22a17118b46c20c2))
- **server**: the head scanner steps byte by byte only through a line that can frame a body ([`83eff1af`](https://github.com/novis-lang/novis/commit/83eff1afb2a6140890bb507c0e0890397faf9e9b))
- **server**: the two stream cells are made only for a request that runs a program ([`4a83ceaf`](https://github.com/novis-lang/novis/commit/4a83ceafa4d6762189cd204a6bf8e8697215c3e9))
- **session**: the session benches are recorded again, and get and remove are constant ([`fd22d06c`](https://github.com/novis-lang/novis/commit/fd22d06c6e8a606a37ab7a4407a5637f0f6996b4))
- **start**: `nv start-cost --floor` measures the Linux start floor, and the size's share is recorded ([`cd1ab688`](https://github.com/novis-lang/novis/commit/cd1ab68876fa857f83c993918dcefdbe1895d6e5))
- **start**: the built-in manifests are shared as `Arc<Manifest>`, not copied per start ([`ad9622e1`](https://github.com/novis-lang/novis/commit/ad9622e1883bea12cb297f06750c144ec18f547b))
- **stdlib**: BigInt compareTo, neg and abs work on the stored magnitude ([`2be66fe2`](https://github.com/novis-lang/novis/commit/2be66fe2216952a3f546f99baf484abf5f47d0e6))
- **stdlib**: Compress reserves room for its output before it encodes or decodes ([`24381f90`](https://github.com/novis-lang/novis/commit/24381f90b05f84843d154454628ea3ceddf0f0c1))
- **stdlib**: Compress::compress starts its output empty again ([`f736ff90`](https://github.com/novis-lang/novis/commit/f736ff90c013efdb9a8cf29048480db9348d15fb))
- **stdlib**: Core\Json::isValid reads the document and builds nothing ([`fdf2fedc`](https://github.com/novis-lang/novis/commit/fdf2fedc1edd2a7142e767aa571f45aef85074dc))
- **stdlib**: File::readLine reads ahead into a buffer kept beside the open file ([`d8e98e00`](https://github.com/novis-lang/novis/commit/d8e98e00ec4ab676355dded9ae42c1f6e83b1b41))
- **stdlib**: File::readLine zeroes its read-ahead buffer only when it grows ([`d9908516`](https://github.com/novis-lang/novis/commit/d9908516e15295218bd4fe36ede282e8bbed7c43))
- **stdlib**: Net Stream::read and Datagram::receive read into a buffer per thread ([`880c03a2`](https://github.com/novis-lang/novis/commit/880c03a25bae124a914693cdc0f68b2c65105893))
- **stdlib**: Regex::replace and replaceWith reserve the subject and return it on no match ([`8206ea76`](https://github.com/novis-lang/novis/commit/8206ea761c9a5ba715597829317ea7b65194f62f))
- **stdlib**: Str::trim returns its argument when nothing is trimmed ([`b60d85d2`](https://github.com/novis-lang/novis/commit/b60d85d22365f6521b986de2142672efa705f95a))
- **stdlib**: Zip::extract decompresses every entry into one block ([`9aea54f0`](https://github.com/novis-lang/novis/commit/9aea54f0ede3d0142ec7181b7422527a6f742738))
- **stdlib**: a Core\Request body read allocates no error name unless it throws ([`04a65b6c`](https://github.com/novis-lang/novis/commit/04a65b6c2fffafa89f1d0b02cfee8d501e131a0e))
- **stdlib**: a collection loop's cursor allocates no empty pairs array, back to seven allocations a round ([`5fd64fc1`](https://github.com/novis-lang/novis/commit/5fd64fc18197116f97d5f8f19b88923a871c2b78))
- **stdlib**: a keyed CSV row retains its header names ([`5515ef90`](https://github.com/novis-lang/novis/commit/5515ef908900d8da39b26b6e61a733309e965dcb))
- **stdlib**: a loop over an ObjectMap or ObjectSet shares its store and copies it only on a write ([`5c44cd5d`](https://github.com/novis-lang/novis/commit/5c44cd5d63f8eff468edf36d61af0439f4a35839))
- **stdlib**: a reply body is read in 64 KiB steps straight onto its buffer ([`9c61b787`](https://github.com/novis-lang/novis/commit/9c61b787fbee7c07813a57fcfce211fd6a6ec034))
- **stdlib**: a split with a limit and a search that ignores case read only what they need ([`00aa18de`](https://github.com/novis-lang/novis/commit/00aa18de62d9132caa80df2ba1df1a59b5d3041f))
- **stdlib**: an ObjectMap or ObjectSet keyed by a class stores each object by its identity ([`d6dc7a2f`](https://github.com/novis-lang/novis/commit/d6dc7a2fb844fed7a9968cf4be4a52c36df2549e))
- **stdlib**: an ObjectMap or ObjectSet keyed by exactly string or int stores the key as it is ([`e82cfd3e`](https://github.com/novis-lang/novis/commit/e82cfd3e4780dd3b830e5de950c19016c03915bb))
- **stdlib**: append, prepend, replaceRange, slice and sort keep their old code ([`426919d9`](https://github.com/novis-lang/novis/commit/426919d92bca444394ccf314fdecdd6685f796f3))
- **stdlib**: appendAll, padStart, padEnd, overlay, overlayDeep and underlay change a sole array in place ([`742e3626`](https://github.com/novis-lang/novis/commit/742e3626f296a5a3444d4ed0339a59cb08172510))
- **stdlib**: every Core\Arr member and testing feature this goal changed is measured again ([`55d45ade`](https://github.com/novis-lang/novis/commit/55d45ade4e7155e484d27409b64f056bfe28d5a1))
- **stdlib**: replaceRange, filter, withoutNull, unique, diff and intersect change a sole array in place ([`a1982946`](https://github.com/novis-lang/novis/commit/a1982946d14eecfec646b35aa7d452e6a364da11))
- **stdlib**: reverse, sort, sortByKey, values, map, mapKeys and flip change a sole array in place ([`d05a2fea`](https://github.com/novis-lang/novis/commit/d05a2feabb8cff92808510cc57323afe0b864781))
- **stdlib**: the bucket, set and appending array members allocate per result ([`36972375`](https://github.com/novis-lang/novis/commit/3697237546ce28df48098e42c2d2678dc5298c2a))
- **stdlib**: the members this goal changed are measured again ([`37dc67f1`](https://github.com/novis-lang/novis/commit/37dc67f160ff2359d15bb287d4e3fda117400a21))
- **stdlib**: the members this goal changed are measured again ([`4858965e`](https://github.com/novis-lang/novis/commit/4858965ede718777c7f672de1e494da18db35261))
- …and 8 more, in the full changes below.

#### Formatter

- **fmt**: cargo fmt --check is clean over the workspace ([`7d0d7064`](https://github.com/novis-lang/novis/commit/7d0d70641ef3c9ddce813c9a11c0e9d98e3cd855))
- **fmt**: four corpus files and the Time-Date reference block are formatted ([`c49a3e16`](https://github.com/novis-lang/novis/commit/c49a3e165b964d3058272b219b786e7d7e1cbb10))
- **fmt**: http.rs is formatted as rustfmt writes it ([`42ae5e46`](https://github.com/novis-lang/novis/commit/42ae5e46ba9957de91530fdaf82cd9ebfa032512))
- **fmt**: the checker's borrowed walks and File::readLine are rustfmt clean ([`937ae854`](https://github.com/novis-lang/novis/commit/937ae854a51c55eba0feec8acdd638d414146b84))
- **fmt**: the goal's edits are formatted and the comparison page renders its recorded bench ([`bcfeec6a`](https://github.com/novis-lang/novis/commit/bcfeec6ac28dd63eee1fec68036129e835fe0547))
- **fmt**: the tree is formatted and its rendered pages match their sources ([`82a92afe`](https://github.com/novis-lang/novis/commit/82a92afe579ab6e188dfda512e4d2a2ced15d093))
- **fmt**: three files are rustfmt-clean and the types rule chapter matches its fragments ([`4904dff5`](https://github.com/novis-lang/novis/commit/4904dff5cb9902f4481b72f2fc74316c6a54e3b1))
- **fmt**: two test files are formatted as rustfmt writes them ([`cbe10627`](https://github.com/novis-lang/novis/commit/cbe10627b3fdb4c0a7404e6aa19a24c6988a33eb))

[Full changes](https://github.com/novis-lang/novis/compare/v0.0.4...v0.0.5) — 941 commits.

## [0.0.4] - 2026-11-15

### Features

- **autoload**: autoload links and a prefixed discover build the map ([`cf4f6ccc`](https://github.com/novis-lang/novis/commit/cf4f6cccb09f4ca1f5f0650e8c6e078806ee96a8))
- **codegen**: a class reference builds only a class new could make ([`d6b0e1f8`](https://github.com/novis-lang/novis/commit/d6b0e1f87705e03ed0b498e913a033a593a26737))
- **config**: a publish moves a generation and fills its snapshots' limits ([`63ac930f`](https://github.com/novis-lang/novis/commit/63ac930fbe2c0939189d291ba90c4e6be7d02eca))
- **config**: a schedule entry's on key is checked at boot ([`dc7f12bc`](https://github.com/novis-lang/novis/commit/dc7f12bc14e691b197e165b3d626b26675dca87b))
- **config**: config dump lists every default in force, and serve says where log records go ([`811a4c90`](https://github.com/novis-lang/novis/commit/811a4c909439427969db686814572126dc34492b))
- **config**: every [http] key a request may set reaches its response, and set refuses the rest ([`e2dd3a7c`](https://github.com/novis-lang/novis/commit/e2dd3a7c318513d4037e328a355754213e4308da))
- **config**: nvs config check resolves each link to another module, and --mounts prints the table ([`7f8fb3ab`](https://github.com/novis-lang/novis/commit/7f8fb3ab85f10cb922b7ad668b091c95dce056cf))
- **db**: SQLite allows a PRAGMA by name, and the reset clears the generated id ([`532b481a`](https://github.com/novis-lang/novis/commit/532b481a5ef7e88390c8eb3400c7efa9dc35abb2))
- **db**: a MySQL row keeps its packet, and a text cell is copied once ([`e5490ccb`](https://github.com/novis-lang/novis/commit/e5490ccbb0f38267c6bdb8fc646646d58940cc00))
- **db**: a database error's message holds no text the server chose ([`47fd4cc1`](https://github.com/novis-lang/novis/commit/47fd4cc17a2d75f1006d29a2e1115b98dea833fa))
- **db**: a failed connect logs the server's text and throws without it ([`85c7cd68`](https://github.com/novis-lang/novis/commit/85c7cd686d142855f2aeffbb91d2f088116e0877))
- **db**: a statement call that binds no secret keeps the server's text ([`be50013a`](https://github.com/novis-lang/novis/commit/be50013a8524a8a3cd91cde4d55d475700da5517))
- **db**: a table names each kind of session state per driver, and the MySQL and MariaDB reset restores the login roles ([`fbfe1223`](https://github.com/novis-lang/novis/commit/fbfe12236575bf1b0ccfbbf04f5d1604db606dfa))
- **db**: the MySQL and MariaDB reset selects the configured database and charset again ([`e098037e`](https://github.com/novis-lang/novis/commit/e098037edb2b98bb3d1efd60b18d477bfc756561))
- **db**: the PostgreSQL reset discards sequence state, and startup pins standard_conforming_strings ([`4dbc9032`](https://github.com/novis-lang/novis/commit/4dbc9032c4b4d9df9800d14eeb49114f727842c6))
- **docs**: every reader shows @param, @return and @throws as a Core card does ([`f3d3e0a0`](https://github.com/novis-lang/novis/commit/f3d3e0a07f56b49669161bc637151910b107b766))
- **ext**: a request's end is bounded, and a guest call stops at the wall deadline ([`6fee169b`](https://github.com/novis-lang/novis/commit/6fee169b145f8ac1c9c5ac9de7e71ea41d15cbcd))
- **graph**: every crossing lands in one receiving side, its program's classes then Core ([`a0b8df11`](https://github.com/novis-lang/novis/commit/a0b8df11e79c423bc4fee28e455a89a83dc37aa3))
- **hir**: the checker holds @param, @return and @throws to the method they document ([`594c784c`](https://github.com/novis-lang/novis/commit/594c784c2a88b2b4b1211da003946000ec0cb4a6))
- **host**: a connection's isolate is watched, and cpu_time holds for each turn ([`cd95e751`](https://github.com/novis-lang/novis/commit/cd95e751f44deca96c3bb199da0e313e19fdb3f1))
- **host**: a stream whose reads never park meets its bound every sixteenth read ([`47e41b6a`](https://github.com/novis-lang/novis/commit/47e41b6a22c3376f17f8ea5eb8f68a20bcc34e73))
- **host**: a wait that outlives wall_time names its reason ([`79c07bcf`](https://github.com/novis-lang/novis/commit/79c07bcfb3c909723357a545b67fdccb7761f013))
- **host**: the blocking pool skips a job its task abandoned in the queue ([`9c96bd6b`](https://github.com/novis-lang/novis/commit/9c96bd6bb215a9bbe744e14ebc1b05abe4afcae1))
- **host**: the park funnel ends every parked wait at its tree's wall bound ([`9116135d`](https://github.com/novis-lang/novis/commit/9116135d07615a1b09a800ea95b139e46e29c16e))
- **instance**: every Core class with instances says what its slots hold ([`a09f5d40`](https://github.com/novis-lang/novis/commit/a09f5d404fa80ae8b309c178c436706d7de76b1f))
- **json**: Core\Json has its own pull reader, which agrees with serde_json on every saved input ([`a36b94ef`](https://github.com/novis-lang/novis/commit/a36b94efbebe79c9658cda7ca408d6d75eef0066))
- **json**: Core\Json writes every byte itself, escaping each string in one pass ([`2ab1371f`](https://github.com/novis-lang/novis/commit/2ab1371f1660358f5c3c2b6224f37a3cc9851f6d))
- **json**: decode, isValid and Request::json build values from Core\Json's own reader ([`ce60cd45`](https://github.com/novis-lang/novis/commit/ce60cd45d83be35382ea72d5bf2b40150f5811d8))
- **json**: decodeAs fills classes in a loop over Core\Json's own reader, on the task's own stack ([`a59aca99`](https://github.com/novis-lang/novis/commit/a59aca994bbbb038e94ce9d0d64fae67e74cdd72))
- **json**: decodeEach reads through Core\Json's own reader, and the spare stack is gone ([`6c01b4bf`](https://github.com/novis-lang/novis/commit/6c01b4bfc18982f86b90714effdd4c67f9d15351))
- **json**: secret_spans finds secret values in one read of the reader's events ([`d9a98268`](https://github.com/novis-lang/novis/commit/d9a982689a7a2d62b480793162d1dc5ce1a45bf2))
- **links**: a link to an autoload links root is read, checked and lowered ([`2c0e2f3e`](https://github.com/novis-lang/novis/commit/2c0e2f3e2283ee589436ca4f29484a1a68b0dc32))
- **lsp**: a doc tag is offered only where its declaration takes it ([`4591bb30`](https://github.com/novis-lang/novis/commit/4591bb305b78cb88b64648f5e8f777c6d59a0eb9))
- **lsp**: a local variable answers its declaration and every site ([`eeb615d8`](https://github.com/novis-lang/novis/commit/eeb615d87fa3038eb78cca3018d6c9ec32df1a9a))
- **lsp**: a method's parameter is renamed with its @param name and its named arguments ([`77b5a911`](https://github.com/novis-lang/novis/commit/77b5a9119a37293c6d93baa4e1c5905c309bbab1))
- **lsp**: go to definition and hover reach a route of another module ([`6f3bc4e1`](https://github.com/novis-lang/novis/commit/6f3bc4e1e93bf1fb3acdb08420b3fc5c35c13105))
- **lsp**: hover on a method's parameter shows its @param sentence ([`08a22855`](https://github.com/novis-lang/novis/commit/08a228552c1ca793280bef08d0771f9e168fd412))
- **lsp**: the $name after @param is coloured as a parameter ([`924a7175`](https://github.com/novis-lang/novis/commit/924a7175e235b358d09840c0c286c0c29d4616e4))
- **meta**: a derived class carries its JSON schema in nvs meta --json ([`6db3f44c`](https://github.com/novis-lang/novis/commit/6db3f44c8397b8739274a994c0b8cbbecb40ec04))
- **mounts**: a mount block takes canonical, and one function picks the row a link to another module goes through ([`e5140bc6`](https://github.com/novis-lang/novis/commit/e5140bc6aa5b8530c02e85f88a275d589f4a2083))
- **nv**: bun nv ci --green says whether main's tip is pushed and green ([`e25c5d7b`](https://github.com/novis-lang/novis/commit/e25c5d7b008a5785dbe4ae3fb935eae5e4548279))
- **pkg**: every command but a locked fetch refuses a signed file older than seven days ([`e071882b`](https://github.com/novis-lang/novis/commit/e071882bbbb31ad663b1c82585e074e84106c752))
- **registry**: a retraction's log entry waits until the time it shows ([`9144046d`](https://github.com/novis-lang/novis/commit/9144046d5f6491016d29a18f9569119ef87cdfb7))
- **registry**: a token of a lapsed account or one with no verified channel does nothing ([`3c5c5af5`](https://github.com/novis-lang/novis/commit/3c5c5af5c048fa05c430047a8695ae93ed0f7b5a))
- **registry**: an owner sees and cancels a waiting retraction or advisory on the package page ([`49c58478`](https://github.com/novis-lang/novis/commit/49c5847856f55703ee782e1bbbb6e11bc63c34dd))
- **registry**: an owner with a passkey cancels a waiting retraction or advisory ([`d42f87a2`](https://github.com/novis-lang/novis/commit/d42f87a24653a75c0bf33f24ae8ef72ef843474d))
- **runtime**: a call by name checks each argument against its declared type ([`a2784d94`](https://github.com/novis-lang/novis/commit/a2784d94165ecc12524f4e7ce233aa387b0a5356))
- **runtime**: a failed conversion never shows a text operand ([`2beb6bfd`](https://github.com/novis-lang/novis/commit/2beb6bfd89aa5fab961ab42c4e28d8aee65a8953))
- **runtime**: a hooked property write and a bare callable call check the declared type ([`54c03db6`](https://github.com/novis-lang/novis/commit/54c03db685e7b03372e14bc13d13ca2082b71a31))
- **runtime**: a slot check tests what an is test tests ([`3d073952`](https://github.com/novis-lang/novis/commit/3d073952a99aba7e6186caebb5ca4e07db2efa33))
- **runtime**: an erased read or call never returns a secret ([`8bd7bc3a`](https://github.com/novis-lang/novis/commit/8bd7bc3abcde5b9b4e578844a8024c4755e45308))
- **runtime**: construct and forClass ask the one question the copy doors ask ([`00c81fc5`](https://github.com/novis-lang/novis/commit/00c81fc5c152b938cd71df3e6e238c15e4afcc91))
- **schedule**: reload and failed entries run from one process-wide Events ([`7b6cb3cb`](https://github.com/novis-lang/novis/commit/7b6cb3cb8de24b322585d7389458250ef86e231f))
- **schedule**: start and stop entries run, and every run reads one map ([`8823ff30`](https://github.com/novis-lang/novis/commit/8823ff308a55941f2a8b1309de4c664a59efc265))
- **security**: a package sets only limits and restores only what a package set ([`f3965187`](https://github.com/novis-lang/novis/commit/f39651871d53bff3e7c13141b5265e640d373bef))
- **security**: an extension call and a third-party extension's source ask the namespace ([`e91c5111`](https://github.com/novis-lang/novis/commit/e91c5111ed6f56b4b2cf00641e03003dd7fd3a51))
- **security**: every Core class has capability rows or a reason for none ([`cb877e01`](https://github.com/novis-lang/novis/commit/cb877e01725f9ae0121d584b2f1e705e7da00b81))
- **security**: reading the process environment is the capability env ([`7a6e8cce`](https://github.com/novis-lang/novis/commit/7a6e8cce23dcf664b38bcc6d19897f61735b9c2d))
- **security**: spawn script, a queued job and an upgrade ask the calling namespace ([`9c2cd549`](https://github.com/novis-lang/novis/commit/9c2cd549d01848b060ae49344999296279977448))
- **serialize**: decode checks every slot of a Core class it builds ([`a43a74f2`](https://github.com/novis-lang/novis/commit/a43a74f2a96d5204c7656457ee3861b6a29a8d5b))
- **serve**: a link to another module goes through the mount the server picks at boot and reload ([`d8adfe7e`](https://github.com/novis-lang/novis/commit/d8adfe7e456094afb0e853f673e3b912851fbb99))
- **serve**: a served program's built-in components are loaded before the server accepts ([`272945a6`](https://github.com/novis-lang/novis/commit/272945a625f90474962724b8471b6b3743cbc1b0))
- **server**: a request's own [http.headers] and [http.cors] settings shape its response ([`8a96e4d1`](https://github.com/novis-lang/novis/commit/8a96e4d120df1673e3c86e3507ef9563a4c034e1))
- **server**: a streamed response is answered under the request's own [http] settings ([`e72ccefd`](https://github.com/novis-lang/novis/commit/e72ccefd474570e7535914889d1c982b7e9392d1))
- **server**: an event stream takes a max_open place like a WebSocket ([`24aabe02`](https://github.com/novis-lang/novis/commit/24aabe02b85f259fdc891181981cc515779b2465))
- **syntax**: a doc comment parses @param, @return and @throws, and none carries a type ([`ab0916f9`](https://github.com/novis-lang/novis/commit/ab0916f9f74471e8a0ff4524558a79bb22f24d3b))
- **test**: Core\Test::request gives the link to another module that nvs serve gives ([`a2fcae75`](https://github.com/novis-lang/novis/commit/a2fcae75e15275cbb3c5ce3be87249130da91b96))
- **tooling**: a /// TODO: line is a todo and is left out of the docs ([`029c7f6c`](https://github.com/novis-lang/novis/commit/029c7f6c2d7848a7873dc9fb3fb43d41ea693c0b))
- **topic**: a publish encodes once and each subscriber decodes into its own classes ([`566c03a5`](https://github.com/novis-lang/novis/commit/566c03a5bc2ff0bd8b94b424c17d03a16014033f))
- **topic**: a topic name belongs to one application ([`2fccf7d3`](https://github.com/novis-lang/novis/commit/2fccf7d36aeec535c9cf13cef995688ad991dad4))
- **types**: a call or a write with no parameter type refuses a qualified value ([`4841abdd`](https://github.com/novis-lang/novis/commit/4841abdda98d76889b4d7a62ff89792d86925136))
- **types**: a derived codec reads a set of allowed values in both formats ([`64fe687b`](https://github.com/novis-lang/novis/commit/64fe687b9c2bf30c20b54523123758366f38d2d0))
- **types**: a derived codec's fields include every property its parents declare ([`26e0046d`](https://github.com/novis-lang/novis/commit/26e0046dfe218605efc4d1a0148ad3d567c3a263))
- **types**: a member that makes keys from values refuses a secret one ([`ad87963c`](https://github.com/novis-lang/novis/commit/ad87963cb69e416c9b12d5846a08ab8d8a565197))
- **types**: a member that makes keys refuses a tainted key its answer reads back plain ([`8018df2a`](https://github.com/novis-lang/novis/commit/8018df2ac8b22e8f906fcb3077b7de599b34ab4f))
- **types**: a secret value enters mixed only where secret mixed is written ([`c7f8a2e4`](https://github.com/novis-lang/novis/commit/c7f8a2e49723fbb33a6ea44ba59678b8c813244c))
- **types**: a type test and a conversion keep secret and tainted ([`f99e1efc`](https://github.com/novis-lang/novis/commit/f99e1efc0404189c126e0b6ebf9eade644261ca0))
- **types**: one check guards every key position, and a secret is never a key ([`42af288f`](https://github.com/novis-lang/novis/commit/42af288faa8332a5a141723b439d7113d232c423))
- **types**: one matrix tries secret and tainted at every position that erases a type ([`0287a079`](https://github.com/novis-lang/novis/commit/0287a079001e0737845de1daa04826dc8781c89b))
- **vscode**: the grammar colours the five doc comment tags ([`4754ded2`](https://github.com/novis-lang/novis/commit/4754ded25b2daa57c6d96c015c96e7a289d25464))

### Fixes

- **abi-probe**: the wasm probes build with wasmtime's anyhow feature again ([`6b86ab3a`](https://github.com/novis-lang/novis/commit/6b86ab3aca7443b5fbea178b9a7206cc9a22cb7e))
- **cli**: the --events publisher reads the configuration after the run has it ([`bd244308`](https://github.com/novis-lang/novis/commit/bd2443089997386ad25a933eb0534828c01ba093))
- **config**: a breach names a well-known group in English, and the gate's tests send the viewer token ([`c46235be`](https://github.com/novis-lang/novis/commit/c46235be84ece762ba69fb2a6bfefd40dd16b7b6))
- **config**: an inline secret directive leaves the merged table, and every dump prints it <secret> ([`7461bb58`](https://github.com/novis-lang/novis/commit/7461bb583ad56ebb43bbc7a1c67a480dcdec0165))
- **config**: every surface that lists the grants names env ([`1d2aa0f4`](https://github.com/novis-lang/novis/commit/1d2aa0f4ea837eff80c51d2fc24ed2936e713eb4))
- **config**: the Windows ownership check refuses every other account's write entry ([`9bfc5d4f`](https://github.com/novis-lang/novis/commit/9bfc5d4f72bdc18e976ddc4aa65335c37d355ea4))
- **crypto**: KeyPair::read names the key format it was given and the command that converts it ([`89ecacb8`](https://github.com/novis-lang/novis/commit/89ecacb8ac3eeacf0286d6763732241de8258ee1))
- **csrf**: a token writes the session only when it draws the identifier ([`8a93550e`](https://github.com/novis-lang/novis/commit/8a93550e1f0fe2977ab14e120d1941aaceefbb0b))
- **db**: a MySQL row with octets after its last cell is InvalidData ([`df0eb588`](https://github.com/novis-lang/novis/commit/df0eb5880333612107975498a971c163fc031fae))
- **db**: a SQL Server datetimeoffset decodes across 0001 to 9999 ([`c8ada7c1`](https://github.com/novis-lang/novis/commit/c8ada7c14c676027d27b48fad955f54e4a8f6bf8))
- **db**: a SQLite request cannot make the schema writable ([`64bb9542`](https://github.com/novis-lang/novis/commit/64bb95420d6cb21112ef77e59b0fabe76ea88bd7))
- **db**: a column default reaches DDL only as a typed literal ([`37205d79`](https://github.com/novis-lang/novis/commit/37205d79d93739eba348176d70edfa02e4c65db6))
- **debug**: the viewer needs its token on every bind, loopback too ([`17961ca2`](https://github.com/novis-lang/novis/commit/17961ca23d0c062e049c92b603472a2ace3e2f24))
- **diagnostics**: an @param that names no parameter is E0335 ([`d7f03202`](https://github.com/novis-lang/novis/commit/d7f032023650f894194614184151f24a246ecbe9))
- **ext**: a crossing value is counted once, and the pool has a place for every request ([`80edd4a1`](https://github.com/novis-lang/novis/commit/80edd4a16a526e07a68e00c33b2e929fe0cb82d2))
- **ext**: a guest stops at the tick after its request passes the memory ceiling ([`109d8e7b`](https://github.com/novis-lang/novis/commit/109d8e7b6d0bc062c697491618f66e8227ab5e20))
- **ext**: the instance pool has at most 4,096 places, because its table pool commits memory ([`7ec95769`](https://github.com/novis-lang/novis/commit/7ec957692e53284c27628774ba34e91c02446761))
- **gate**: links-between-modules passes verify, the doc links and the proofs word bound ([`ba0f22ef`](https://github.com/novis-lang/novis/commit/ba0f22eff7e674adfa1b24adc7002b286f15d03a))
- **gate**: request-path-per-core's rule chapters, fuzz lock and Csrf figures are current ([`0b6d01cf`](https://github.com/novis-lang/novis/commit/0b6d01cfe8e038ae56a0d221b513e78593b8aa7f))
- **gate**: the rule chapters are current, and two gate tests hold under load ([`78eebf4c`](https://github.com/novis-lang/novis/commit/78eebf4cd1757d611859a87899b8e6c6a1359c86))
- **host**: a rerooted connection task charges its CPU to its new request ([`b4b0bd32`](https://github.com/novis-lang/novis/commit/b4b0bd32894d6defa7671cb2551fd819db907a7a))
- **ir**: a `.` operand or string hole keeps its read while a later operand can free it ([`9df83490`](https://github.com/novis-lang/novis/commit/9df834909e9ea32ce5f62b5a2fa69dd498661a14))
- **ir**: a `Core` receiver and a keyed read's receiver stay alive while later code runs ([`e10b66ec`](https://github.com/novis-lang/novis/commit/e10b66ec8b360c2971d5532134ee0443dbbae868))
- **ir**: a binary operand and a `match` subject keep their read while a later operand can free it ([`cac70bfd`](https://github.com/novis-lang/novis/commit/cac70bfd32d2c6ffab760e2ba237b1ac2c695d6a))
- **ir**: a borrowed call argument keeps its read while a later argument can free it ([`d99711a9`](https://github.com/novis-lang/novis/commit/d99711a9556dd7da0fb8b09ca7750209c6f00fcb))
- **ir**: a rendered format and a guarded element store keep what they borrow ([`c619a1a3`](https://github.com/novis-lang/novis/commit/c619a1a392e1519dacf2b7a1b036858ec595393e))
- **ir**: a spawn option and a route link argument stay alive while later ones run ([`ea673cde`](https://github.com/novis-lang/novis/commit/ea673cdef7525890f5866fba6d540e7ee61a0223))
- **ir**: a stop at a function's entry releases the arguments the callee owns ([`02358b5c`](https://github.com/novis-lang/novis/commit/02358b5c1a073e9d72bbe4ec4cf8059ce9daacd0))
- **ir**: a store keeps its receiver and keys alive while its value runs ([`0d6ddfa4`](https://github.com/novis-lang/novis/commit/0d6ddfa4de1adc428898a9c7522d084668d7f316))
- **ir**: a toString, a property guard and a generator factory keep what they borrow or own ([`ab47e05b`](https://github.com/novis-lang/novis/commit/ab47e05b14cc245065d7585f3cf21aed1463909c))
- **ir**: an element read keeps its borrowed array while its key can free it ([`44642751`](https://github.com/novis-lang/novis/commit/44642751eec7fd58c2e02170fc126e3beb6f4a25))
- **ir**: an inout loop walks the array it began with and writes by key ([`12931269`](https://github.com/novis-lang/novis/commit/12931269e82e56a5a912fef8b68e206ee1efdb0f))
- **ir**: an object ordering keeps its left operand while the right one runs ([`45d528a4`](https://github.com/novis-lang/novis/commit/45d528a42ee0cd77736c570d34d51a4ee03baefd))
- **json**: a mixed field decodes a JSON null, in a document and in a row ([`1d742740`](https://github.com/novis-lang/novis/commit/1d7427408f84d1b1e11d697984fa0d9ff0fe9505))
- **log**: with no [log] target every record goes to stderr and never into a response ([`51994027`](https://github.com/novis-lang/novis/commit/51994027b27c08cef93abc90c5b734a197f0e414))
- **lsp**: a file in an ignored folder finds the program that loads it ([`ee6896ee`](https://github.com/novis-lang/novis/commit/ee6896ee40204172ac80ba0e390c98b1e068f904))
- **meta**: a component's promoted properties have a card, an index line and a place on the website ([`94f422dd`](https://github.com/novis-lang/novis/commit/94f422ddd1b606dec9fec74d1331422f46a71cbf))
- **nv**: a doc comment's tag lines are each one sentence in the comment bounds ([`87e5bf1f`](https://github.com/novis-lang/novis/commit/87e5bf1f007c7df5fb2084f7f91a736f1dc090b5))
- **nv**: the C-dependency ledger drops ittapi-sys, which left the graph ([`3e45f86b`](https://github.com/novis-lang/novis/commit/3e45f86b2749e7bd7603154d1628ebb54d35be38))
- **nv**: the comment bounds keep a doc comment's tags in a typed list ([`668d9ec6`](https://github.com/novis-lang/novis/commit/668d9ec6c717590cbc54d2add2292cc20d7981fa))
- **pkg**: a package carries one package.toml, its own ([`a136ab9d`](https://github.com/novis-lang/novis/commit/a136ab9df1decf3695597131d7deec449ec09a24))
- **pkg**: one function judges every package path, and a git tree entry is one name ([`9d83b478`](https://github.com/novis-lang/novis/commit/9d83b4787e910c21e4cc79af5af7d00f8119ee84))
- **pkg**: the outermost named manifest decides a file's package ([`7760ef38`](https://github.com/novis-lang/novis/commit/7760ef3839934beee358752b007fae9b39cbd40e))
- **proofs**: a promoted property owes no proofs, and the doc-tags pages and perf are current ([`bb03ced3`](https://github.com/novis-lang/novis/commit/bb03ced395b5a4705d1ee80b856224785d9f05fa))
- **proofs**: a with-stderr example's output leaves out the queue worker's warning ([`30ded135`](https://github.com/novis-lang/novis/commit/30ded135751bf2482361f53dac2b5d8069eb3331))
- **proofs**: the perf sweep skips a bench whose service is down and keeps what it measured ([`985570fa`](https://github.com/novis-lang/novis/commit/985570fab7e19cf42120841d062cda100074612b))
- **proofs**: the tree's programs pass typed values where a call has no parameter list ([`12374331`](https://github.com/novis-lang/novis/commit/123743313346ff582daa2db31d376c4edaa83250))
- **registry**: the gate of registry-waits-hold is green ([`904748b0`](https://github.com/novis-lang/novis/commit/904748b0a6bdfe002de5848fdc94795a3a6c326a))
- **run**: nvs run and nvs test resolve a link to another module from any directory ([`aa531b6f`](https://github.com/novis-lang/novis/commit/aa531b6f1fdf0fcbd8df457241e9a77254ea6119))
- **runtime**: `nvs_tasks_in_flight` counts a core's tasks from its first scrape ([`5b5ca564`](https://github.com/novis-lang/novis/commit/5b5ca564782858d43d9569cf1d7c858360a3b682))
- **runtime**: a fault's message is clipped to 8 KiB where it is made, and only abi.rs builds one ([`f4032b3e`](https://github.com/novis-lang/novis/commit/f4032b3eb2633e5ecad2c324db32fe1d2395e857))
- **runtime**: a private member is reached by name only from the class that declares it ([`6aea7973`](https://github.com/novis-lang/novis/commit/6aea7973821145cbccba0901d84971b30b303b46))
- **runtime**: a refused write by name says property and names no internal class ([`61feaf59`](https://github.com/novis-lang/novis/commit/61feaf59b75b6ee1f73394d202a16b035e0dce53))
- **runtime**: a spawned script keeps the ceilings its spawn decided after any Core\Config call ([`ece7e0b6`](https://github.com/novis-lang/novis/commit/ece7e0b6c59664931e1f8ce3b60a527b724718a7))
- **runtime**: a waiting connection leaves the tree its after-response work runs in ([`01e1e0d3`](https://github.com/novis-lang/novis/commit/01e1e0d3c3aba7d5dc22c6e9c4a8ed19c0e87ee4))
- **runtime**: an idle keep-alive connection frees its extension instances ([`24b116ec`](https://github.com/novis-lang/novis/commit/24b116eceea11b449e9cc768f32880336de2a6dc))
- **runtime**: decode refuses every class encode refuses, before it makes an object ([`2c4e7a95`](https://github.com/novis-lang/novis/commit/2c4e7a95110bc2f7b48934514755cccf7731e59a))
- **runtime**: every request gets a fresh tree, so nothing carries over from the last one ([`fece0eaa`](https://github.com/novis-lang/novis/commit/fece0eaa998c28ee3aa3c9f3d01e9c580830f809))
- **runtime**: no array primitive holds a panic a program reaches ([`a1559efe`](https://github.com/novis-lang/novis/commit/a1559efe942175d0ca4609a2fe19ab03bcb0ed21))
- **runtime**: no object primitive holds a panic a program reaches ([`96fb2696`](https://github.com/novis-lang/novis/commit/96fb2696147693ebaeaf4c8029f283b1cea8f992))
- **runtime**: no primitive in the runtime holds a panic a program reaches ([`0cf398a7`](https://github.com/novis-lang/novis/commit/0cf398a7d23e3821bdbfe91d4cc49a2be2e626fb))
- **runtime**: no string, value or arithmetic primitive holds a panic a program reaches ([`ef187958`](https://github.com/novis-lang/novis/commit/ef1879583437c8f120855c12b0b5933a3e172c84))
- **server**: a listener asks the kernel for its longest accept queue, and the flood case waits for late requests ([`a01d7b18`](https://github.com/novis-lang/novis/commit/a01d7b1867e3b7b24deed8c96a84c1cc412ca10e))
- **server**: a new connection waits for its first request under keepalive_timeout ([`022b1487`](https://github.com/novis-lang/novis/commit/022b148763bf7032636d02ca75fdab32d552ad3c))
- **server**: only a message restarts a WebSocket idle timeout ([`b5bcf8fc`](https://github.com/novis-lang/novis/commit/b5bcf8fc9c87a371ea71f28e8dc523fe8eb019b8))
- **session**: a destroyed session stays destroyed on every store ([`f75e0751`](https://github.com/novis-lang/novis/commit/f75e0751c89c28bda021f191d3635c9896f60897))
- **session**: a session row is keyed by its application on every store ([`1d385d85`](https://github.com/novis-lang/novis/commit/1d385d85fb220cbbd6e31dcc37018d59807c0a65))
- **site**: a viewer shot opens the debug viewer's token link first ([`4bd9a5d6`](https://github.com/novis-lang/novis/commit/4bd9a5d643c186440d7bc35601d69bbac3f9f317))
- **stdlib**: Core\Storage::get reads a whole object through the one bounded reader ([`b901a89a`](https://github.com/novis-lang/novis/commit/b901a89ab19acf4c8a11bd9aae5a2d44273d3fc2))
- **stdlib**: a backtracking regex search stops at the request's CPU limit ([`d7d5f970`](https://github.com/novis-lang/novis/commit/d7d5f970ef3bd25f61bc958023ef43131edcae00))
- **stdlib**: a repeated JSON key and a refused header, redirect or cookie quote the caller's text ([`0acc9670`](https://github.com/novis-lang/novis/commit/0acc9670868d1af85ab510682cb701e27f6501ca))
- **stdlib**: a wide Core\BigInt product polls the request's deadline between pieces ([`439f3c5c`](https://github.com/novis-lang/novis/commit/439f3c5cfaecf0251299bc2d97a4644bf9f5d0c7))
- **stdlib**: an HTTP body, a store reply, a file session and a cache entry ask the memory ceiling before they are held ([`aaed0fb5`](https://github.com/novis-lang/novis/commit/aaed0fb59e21287c9970530c4bbca632ea11d8e6))
- **stdlib**: every Core walk over caller-sized input polls the request's deadline ([`b8742450`](https://github.com/novis-lang/novis/commit/b87424507a33e1c0d6c8cc8bfa08174fe96ee43f))
- **stdlib**: every digest, every encoding and the native sort stop at an expired deadline ([`6fd15a5b`](https://github.com/novis-lang/novis/commit/6fd15a5b16076e56be321f24cae5e412574783fc))
- **stdlib**: every key derivation asks the request's CPU time before the first HMAC ([`8fd58f82`](https://github.com/novis-lang/novis/commit/8fd58f82556504b418cbd6186c77c38bedef6e9a))
- **stdlib**: every wide Core\BigInt call polls the request's deadline between pieces ([`f2dd5017`](https://github.com/novis-lang/novis/commit/f2dd5017e6fe201a56f3d9518d8577927b71860e))
- **stdlib**: the source scans read every shipped line of the cache and the compressor ([`49315fe8`](https://github.com/novis-lang/novis/commit/49315fe8eeaea42f5329b0a423034670ffe0a503))
- **test**: a folder walk goes into no package below the named folder ([`00a9c925`](https://github.com/novis-lang/novis/commit/00a9c925f8549bc1a61a834f42159475643aeed7))
- **test**: nvs test runs no test of a package the program loads ([`5a25d0e4`](https://github.com/novis-lang/novis/commit/5a25d0e4f5e4827d68f85e405740af80fe5f35a4))
- **types**: a secret in a literal written as an argument keeps its qualifier ([`c9e13b8b`](https://github.com/novis-lang/novis/commit/c9e13b8b40456d24d181161b7df355137c4473c2))
- **types**: a signature a property declares has its marker class ([`390182cc`](https://github.com/novis-lang/novis/commit/390182cc73ae00053d31b454e1b1c8cb646d538c))
- **types**: an argument's array element that does not fit names its declared type ([`8b11c0a9`](https://github.com/novis-lang/novis/commit/8b11c0a97905270de5ecfe354ca3da2ccf84e284))
- **types**: an extension's mixed parameter refuses a secret, and one mistake reports once ([`a631f0ba`](https://github.com/novis-lang/novis/commit/a631f0ba07e496a513ad8fca3c1cd6b044757421))
- **verify**: the goal's gate finds the rulebook current and two tests hold under load ([`0246cf0f`](https://github.com/novis-lang/novis/commit/0246cf0f3a52b84a57c357d96eb3993a6fda38ae))
- **vscode**: a /// doc comment line has no background, like every other comment ([`7ba67d44`](https://github.com/novis-lang/novis/commit/7ba67d44446d7ab3ed2e0a59242b5408b281d1d1))

### Performance

- **arrays**: a nested write is one write-through that copies only a shared level ([`cfea66d5`](https://github.com/novis-lang/novis/commit/cfea66d50986200c634b7f165114608426f31589))
- **arrays**: an append to a string element grows it where the array stores it ([`37850414`](https://github.com/novis-lang/novis/commit/37850414515380af75c84cee32ff6ca0d0a334df))
- **arrays**: an array or string passed at its last use is moved into the call ([`245594ba`](https://github.com/novis-lang/novis/commit/245594ba56eef1666b75c05e63227d625b57069d))
- **codegen**: a literal's retain and release are not emitted ([`0163636e`](https://github.com/novis-lang/novis/commit/0163636e10d44efc6a0f6e65a19e9769f671b0ff))
- **codegen**: a retain of a string, object or array makes no call ([`f6b8c63d`](https://github.com/novis-lang/novis/commit/f6b8c63df9d1d1822887447709a466682d973c7e))
- **config**: the door's settings are parsed once per snapshot, and a configured log file stays open ([`863dec7a`](https://github.com/novis-lang/novis/commit/863dec7a4cdc574997ade1b1e8aab53094ce5ffb))
- **core**: Core\Arr's perf figures are measured on the key-checking stdlib ([`7afa92ef`](https://github.com/novis-lang/novis/commit/7afa92ef94f1143ea77d9443983e5574d19e689b))
- **ext**: the built-in components are stored with Brotli and expanded only on a cache miss ([`daa31957`](https://github.com/novis-lang/novis/commit/daa319576b9fff2570565f2a125b58077db5e803))
- **json**: a decode keeps its first four open levels inline, and every Core\Json record is at or below its last ([`17b54694`](https://github.com/novis-lang/novis/commit/17b546941bcdb0f4fb244d98322f2646f87a1680))
- **json**: the JSON and attribute features carry figures measured on the new tree ([`8cb9cc61`](https://github.com/novis-lang/novis/commit/8cb9cc613a885ede1333c1c8ba129d6b27b3b4f9))
- **json**: the five Core\Json members that met their declarations are measured again ([`17f37e68`](https://github.com/novis-lang/novis/commit/17f37e68a2bd7c7ef50bdf06e9ef3a374e2b872c))
- **lang**: the type, error and attribute chapters' perf figures are measured again ([`46724419`](https://github.com/novis-lang/novis/commit/467244196b20e018f73ea7b95635e4aebb3a9750))
- **proofs**: Core\Router, Core\Test and lang:programs are measured again after links-between-modules ([`4baaf905`](https://github.com/novis-lang/novis/commit/4baaf9053c9e650cfa644fad5aa289c3feaf01bf))
- **proofs**: every member and chapter the goal changed has a current figure ([`edf72d1a`](https://github.com/novis-lang/novis/commit/edf72d1a3c0ef5786092549cb4dc0f0d009ec0aa))
- **proofs**: the Core\Session and Core\Cache records are measured again ([`1fa991ee`](https://github.com/novis-lang/novis/commit/1fa991eeed5f25bb0a3d8ca2836f95a69f52b35e))
- **proofs**: the benches this goal's files reach are measured again ([`add9c4d4`](https://github.com/novis-lang/novis/commit/add9c4d4006067fe39033ed6533c27bf5687d724))
- **proofs**: the nine Core\Session records are measured, and waits-are-bounded's gate is green ([`921feac5`](https://github.com/novis-lang/novis/commit/921feac5a87162a06442fb94695fb2c3ac39b85b))
- **proofs**: the reflection, test and two chapter groups are measured again ([`986cec9e`](https://github.com/novis-lang/novis/commit/986cec9efb533483fdd84c03ca5c3ea32025767c))
- **proofs**: the statements chapter and Core\Test figures are measured again ([`d27d2ffa`](https://github.com/novis-lang/novis/commit/d27d2ffa2e810d18b993707d875f2836743e41ff))
- **reflect**: ParameterInfo's perf figures are measured again ([`a6abcd8c`](https://github.com/novis-lang/novis/commit/a6abcd8c584338dfd110782893804b0b43c5d824))
- **runtime**: a request head is one buffer, and a rerun shares it ([`49ed6937`](https://github.com/novis-lang/novis/commit/49ed6937fedc4ee04a64ee816d230cf6a099c69e))
- **runtime**: a successful call by name allocates nothing ([`3845845a`](https://github.com/novis-lang/novis/commit/3845845ab3abdc5a335756c55e86df5f07101e02))
- **serve**: a mount's entry is read from its core's slot, with no lock ([`0c2f01a6`](https://github.com/novis-lang/novis/commit/0c2f01a6724c45e21ee1bc19baee55503cee755c))
- **server**: a keep-alive request's shared writes are counted, and held to 48 ([`ae8ae89a`](https://github.com/novis-lang/novis/commit/ae8ae89a509a2d78aa78d5311fa6bbd793dec2d0))
- **server**: a request holds one snapshot reference, and makes 34 shared writes ([`645e2397`](https://github.com/novis-lang/novis/commit/645e239751630d608868fb53ac9d3b7c68167c42))
- **server**: a static file's lookup, open and chunk reads run off the core ([`0c637546`](https://github.com/novis-lang/novis/commit/0c637546b47282868ee34e929e9b1243c063f969))
- **server**: the door reads its core's record of the publish and policy ([`a05a367e`](https://github.com/novis-lang/novis/commit/a05a367ebf3284f29bb0fffb444998d69efcee2f))
- **stdlib**: every member whose source the goal changed is measured again ([`9a2c2c22`](https://github.com/novis-lang/novis/commit/9a2c2c22e41cb2714548f9a28f17a544c7a8fb02))
- **stdlib**: the members whose doors changed are measured again ([`dc6c1b18`](https://github.com/novis-lang/novis/commit/dc6c1b183122b48e85eebff9acd834b19b35f250))
- **strings**: an append of an interpolation or a chain writes its parts into the target ([`104f784e`](https://github.com/novis-lang/novis/commit/104f784e81f17143849f327e9833cbb9dce043fc))
- **strings**: an append to a plain property or static property grows its string in place ([`434ba14d`](https://github.com/novis-lang/novis/commit/434ba14d4c277e96031ceee44333508d9a3d1abc))

### Formatter

- **fmt**: nvs fmt writes a doc comment's tags in one order, and a doc tag error never stops it ([`ed6b0ba3`](https://github.com/novis-lang/novis/commit/ed6b0ba31b9154d5a5fb4c47e60bf0f79aaf9135))
- **fmt**: the derive examples, fixtures and packages keep the formatter's layout ([`0ed6b5c0`](https://github.com/novis-lang/novis/commit/0ed6b5c034de5c6bfff280b893dc1813e1223505))
- **fmt**: the goal's hostile cases are formatted and the statements chapter is rendered ([`39c9949f`](https://github.com/novis-lang/novis/commit/39c9949fd65cb8c9f4a9bcf40f9888858200592e))
- **fmt**: the lowering and the database row module are rustfmt-clean ([`dfbab53a`](https://github.com/novis-lang/novis/commit/dfbab53aa4e6b62713ba04d40e214f41fc0922fd))
- **fmt**: the slot-type files are formatted as rustfmt writes them ([`f8389632`](https://github.com/novis-lang/novis/commit/f8389632f7dd3a2fb9338845137aae38f044808a))
- **fmt**: the tree is formatted by rustfmt again ([`5293f75f`](https://github.com/novis-lang/novis/commit/5293f75fa089dff4916c1a6e1dda0dcee56a14ea))

### Internal

321 further commits: docs (201), test (59), chore (56), refactor (2), build (2), wip (1).

[Full changes](https://github.com/novis-lang/novis/compare/v0.0.3...v0.0.4) — 524 commits.

## [0.0.3] - 2026-11-10

### Features

- **apps**: apps/chat shows WebSockets and apps/poll shows server-sent events, each with its website page ([`13159de2`](https://github.com/novis-lang/novis/commit/13159de2aca6234e650a6a17e420e3a07b2a664f))
- **apps**: chat deploys with nvs.toml and one production.toml, as poll does ([`c9797093`](https://github.com/novis-lang/novis/commit/c97970936dd12510217e10e3c3a3a6664aad44a4))
- **apps**: poll's security policy is set in nvs.toml, for every response ([`082b8053`](https://github.com/novis-lang/novis/commit/082b8053758492fbd4216bcd44c00ebc3574ea6e))
- **ci**: a real release needs a green full CI run of main's tip, not a dry run ([`9c43636c`](https://github.com/novis-lang/novis/commit/9c43636c5d7c4e821c33e0a09fa338b3f37fe694))
- **cli**: NOVIS_PARSE_ONLY makes nvs check its command line and exit 0, running nothing ([`8f8f4da5`](https://github.com/novis-lang/novis/commit/8f8f4da5412aeffdffe10c87fd21be2eb80fbd2f))
- **cli**: a request file's body after --BODY-- may hold any bytes ([`41677edd`](https://github.com/novis-lang/novis/commit/41677edd59ec58970e368a96c8c8623985aca67a))
- **config**: an owner in Administrators passes the ownership check on Windows ([`13c4cc74`](https://github.com/novis-lang/novis/commit/13c4cc743c30b36ad4d2db0fc81d305954c97ef3))
- **config**: nvs init sets up the data folder and the project file, and offers to restrict its folder ([`bfff166e`](https://github.com/novis-lang/novis/commit/bfff166e7f03f93ddfb05181869568d274c75189))
- **config**: the folder above a checked folder fails only when another account can replace it ([`d6752d1a`](https://github.com/novis-lang/novis/commit/d6752d1a6d12fb82679bb11e146aff83c1e44d65))
- **csv**: Core\Csv::rows decodes a charset one chunk at a time ([`3db03f8a`](https://github.com/novis-lang/novis/commit/3db03f8ad0f77cc2b88e4a3b07e248dd752a7fdf))
- **csv**: Csv::rows reads any byte source, and its cells follow the source's taint ([`3e227c34`](https://github.com/novis-lang/novis/commit/3e227c3409764e7a53eb0f9b722e2f6ef71c7263))
- **deep**: bun nv deep runs the build legs and the release's version step ([`74105c5c`](https://github.com/novis-lang/novis/commit/74105c5c0f305900db25b8f85d86f9dc2e2570ac))
- **diagnostics**: nvs check --count and the editor index count the file-system work they did ([`0ee67eeb`](https://github.com/novis-lang/novis/commit/0ee67eeb7d1fdbdcc8041a49c6e260917909b449))
- **ext**: Core\Pdf and Core\Image read every byte source ([`03b9889a`](https://github.com/novis-lang/novis/commit/03b9889ac12d564344b9b95a8f8c39abd4fcb1fb))
- **format**: a literal Core\Str::format writes each integer placeholder into the result ([`a55599c0`](https://github.com/novis-lang/novis/commit/a55599c0d52f5d7a9ba7ae2d8431b8df67965552))
- **fuzz**: each fuzz target's check is a function cargo test replays over its seeds ([`2398bf57`](https://github.com/novis-lang/novis/commit/2398bf57b95617d48e0abe3bc04391598543244b))
- **html**: sanitize keeps the five value-checked attributes Markdown writes ([`fc0a1813`](https://github.com/novis-lang/novis/commit/fc0a181318e46dd1120e97fcc96a173caa8f7d38))
- **ide**: a file with routes shows R in the Explorer, and its tooltip names each route ([`ff916f38`](https://github.com/novis-lang/novis/commit/ff916f38ed5712b1bea4673b7c545fbf78fcbe5a))
- **io**: Core\IO and Core\IO\File read bytes, and write and append take bytes ([`21640d81`](https://github.com/novis-lang/novis/commit/21640d812e4f43e488c3b4b8baab6f16705a5749))
- **io**: Core\IO::stdinStream gives standard input as tainted bytes chunks ([`b67c68ad`](https://github.com/novis-lang/novis/commit/b67c68adb34f3dcd0b0a581b01b4399f28b3ba06))
- **ir**: interpolated strings and html templates join int and escaped holes as typed parts ([`ec835148`](https://github.com/novis-lang/novis/commit/ec8351480a3648d5fce37818896496498af17b86))
- **json**: encodeEach's pieces carry encode's taint, and a response streams clean ones ([`745de7b7`](https://github.com/novis-lang/novis/commit/745de7b75b3b8a3590b47a65bf5cbe0bb2f3d109))
- **json**: every JSON string Novis writes escapes the characters that end HTML markup or a script line ([`93d8f777`](https://github.com/novis-lang/novis/commit/93d8f777cf1e8cd1e9a3a4327d53608713b34d3c))
- **kit**: a usage wall holds only the login that met it ([`82162fdd`](https://github.com/novis-lang/novis/commit/82162fdd4b3c1641ac57c25112ba9fda82b6641e))
- **lsp**: a Core alias has a stub, a hover card and a completion row ([`78e67e9b`](https://github.com/novis-lang/novis/commit/78e67e9b51ff44e1ea326891f4a6a7f4e089a0ed))
- **lsp**: bun nv lsp-start times the editor's start and prints its index's work ([`e8969ddb`](https://github.com/novis-lang/novis/commit/e8969ddba396ddea4567f74d22a4a8ff226f48f3))
- **lsp**: nvs.inlayHints.parameterNames turns the parameter-name hints off without a restart ([`64250f15`](https://github.com/novis-lang/novis/commit/64250f150f3bed9074eeae599527e68869611071))
- **lsp**: nvs/redactions answers a docComment range per /// line to a client that declared the kind ([`110f8e3e`](https://github.com/novis-lang/novis/commit/110f8e3e2401996f00b01f8275600cf439dd5e21))
- **lsp**: the index build at start shows as work-done progress ([`74e43801`](https://github.com/novis-lang/novis/commit/74e43801cee11d82209dac9d8fdae6fa75979908))
- **markdown**: Core\Markdown::fromHtml writes Markdown from HTML ([`37789209`](https://github.com/novis-lang/novis/commit/37789209facbc7cde4e746ceaa8104be00389695))
- **markdown**: Core\Markdown::toHtml renders CommonMark and GFM through the sanitizer's list ([`6463e25a`](https://github.com/novis-lang/novis/commit/6463e25ac4ace0b6ccf905d74acdd85b236eb28a))
- **markdown**: Core\Markdown::toHtmlEach walks a source one block group per advance ([`da2bcdd5`](https://github.com/novis-lang/novis/commit/da2bcdd5c359b5d0ca47ccd4f9b20ecb2cf978fe))
- **markdown**: Core\Markdown\Live renders text that arrives in pieces ([`e1dc9472`](https://github.com/novis-lang/novis/commit/e1dc94726cf76376aaeeb1fceedcbefc21c828d1))
- **markdown**: a document is rendered in segments, and each reads the whole document's definitions ([`08bbe0a7`](https://github.com/novis-lang/novis/commit/08bbe0a7e022877c9e847cd2fa6206365b40ee79))
- **markdown**: a document renders one block group at a time, and the groups join to the whole HTML ([`1999047f`](https://github.com/novis-lang/novis/commit/1999047f3c171d63ddf7315a33b7a70b9e404475))
- **markdown**: fromHtml holds the whole tree, and a parse fed in pieces gives the same Markdown ([`40a8df38`](https://github.com/novis-lang/novis/commit/40a8df38bbe18dda921df24a9a719c283fa4519b))
- **markdown**: toHtml's link, image, heading and code callbacks change what a document renders ([`23e26c5a`](https://github.com/novis-lang/novis/commit/23e26c5a1bee69bc37d7510c340078fa4830e812))
- **nv**: `bun nv ci --check` runs CI's `rustdoc links` step before it pushes ([`ac8243fd`](https://github.com/novis-lang/novis/commit/ac8243fd3c224d838ecdd0159b23c84ff7a8ed7e))
- **nv**: `bun nv deep` runs every CI job this machine can run, and `bun nv fuzz --all` goes on after a crash ([`a2773216`](https://github.com/novis-lang/novis/commit/a27732169d6d42cae778eb98178e122ea2e3fe4f))
- **nv**: bun nv walkthrough takes pictures of a website walkthrough ([`bb31414d`](https://github.com/novis-lang/novis/commit/bb31414d14ef707ee4ee4d1cccc54a521c75d764))
- **nv**: every WSL step runs in its own test distro, which bun nv wsl makes and checks ([`cf18d84b`](https://github.com/novis-lang/novis/commit/cf18d84bd984867d0410e50e71fab7afaa99c61a))
- **nv**: proxy-validate checks nginx, Caddyfile and Dockerfile files in their pinned images ([`1d84fbaa`](https://github.com/novis-lang/novis/commit/1d84fbaa0ee5273654a3de5d64ab466111a2c340))
- **nv**: the WSL copy's HEAD is the checkout's HEAD, and deep leaves the db services up ([`661a58af`](https://github.com/novis-lang/novis/commit/661a58af3c19f5b269d1ad6f12b5247367b9c242))
- **pdf**: an img and an inline svg are inline boxes in their line ([`3dacbb53`](https://github.com/novis-lang/novis/commit/3dacbb53154d0983eca87303880cb9bda4b6de60))
- **proofs**: a member is named in its class's introduction when the class has one ([`c711b8a2`](https://github.com/novis-lang/novis/commit/c711b8a2433bf4c4e3ec55a68b224ee0c45c5ff4))
- **proofs**: a member that reads through byte_source.rs has its perf staled by it ([`b72f4595`](https://github.com/novis-lang/novis/commit/b72f4595b2c9df78fa24ca6eb9846943a2fed26b))
- **proofs**: a time stop is judged by the sweeps its run measured, not by a fixed slack ([`f7028f34`](https://github.com/novis-lang/novis/commit/f7028f346f20028d78933ee246612805bf65f7dc))
- **queue**: a Core\Queue\Id has toString, parse and tryParse ([`d4122775`](https://github.com/novis-lang/novis/commit/d4122775fa8d85c4f7a0a70f4cecd3165e262c78))
- **queue**: a job row carries a random token, and status, cancel and delete match it ([`5f82a493`](https://github.com/novis-lang/novis/commit/5f82a493ec0d455130cf8ca5d3a6e368650baa90))
- **queue**: every hand-made queue table has the token column ([`7a0a2df3`](https://github.com/novis-lang/novis/commit/7a0a2df309bc88a9121cc7bda7205175a2407ca8))
- **registry**: the package page shows each version's readme rendered once from Markdown ([`59536c04`](https://github.com/novis-lang/novis/commit/59536c04ef71a8f6bd9a8f1ef24ec4288ff4dd43))
- **release**: publishing a release lists the VS Code extension on Open VSX too ([`d76a075a`](https://github.com/novis-lang/novis/commit/d76a075aa91be9a41f66657ad3a3f2232941deda))
- **request**: Core\Request\BodyStream::peek gives the start of the body and consumes nothing ([`18af9b19`](https://github.com/novis-lang/novis/commit/18af9b19abfdfc6abffc5d8114466222747912b4))
- **request**: an upload part and a body stream give their start without being consumed ([`1aaad843`](https://github.com/novis-lang/novis/commit/1aaad843fd4f20efeb6504913df3bda1cee42dfe))
- **runtime**: a body written from an owned buffer takes it whole when the body is empty ([`e5b086f8`](https://github.com/novis-lang/novis/commit/e5b086f8adc302732cc6c8a577fe06dc163b9269))
- **runtime**: nvs_str_concat_parts joins strings, integers and escaped html text in one allocation ([`d9dd8d24`](https://github.com/novis-lang/novis/commit/d9dd8d245ef281c62254eaf4076512e92777424e))
- **runtime**: the request body's hold is shared through an Rc handle ([`cc257a8d`](https://github.com/novis-lang/novis/commit/cc257a8d03eb7e6c41a323878b60bb7bf9e75095))
- **scaling**: a constant bench's sibling is judged by what one operation costs ([`384d11e0`](https://github.com/novis-lang/novis/commit/384d11e0920ad2f44e7980715676e251275a19d2))
- **service**: a command that needs admin rights asks for them itself ([`7b1af697`](https://github.com/novis-lang/novis/commit/7b1af6976a26a19e7c63a4c9b9517f6804ea4410))
- **site**: a walkthrough scene a page shows counts as showing its editor's snippets ([`c35bd20e`](https://github.com/novis-lang/novis/commit/c35bd20e557f85d4ec3275620b4115f80cfbd171))
- **site**: every page with examples shows the nvs.toml they run with, once ([`2163c6b6`](https://github.com/novis-lang/novis/commit/2163c6b64a4470e12b8c332f52219c524dab048e))
- **site**: site --check code names every page code block no check runs ([`eccf3367`](https://github.com/novis-lang/novis/commit/eccf3367c3b9bc39c49e77b6e57978749cdeb795))
- **site**: site --check code parses every nvs line of a shell block, and each other block says why it is not run ([`26e366fd`](https://github.com/novis-lang/novis/commit/26e366fd591398e3811f10ba2383052dd7f484f5))
- **site**: site --check code reads every toml block with nvs config check, and parses json and yaml ([`3492132f`](https://github.com/novis-lang/novis/commit/3492132ff4744cf0ff2596a0655a9ac7ea5a4969))
- **site**: site --check code runs the command each txt block shows the output of, and marks each other one ([`4330bbcb`](https://github.com/novis-lang/novis/commit/4330bbcb1b9dcaf83a00e63019fed30cdb385c3e))
- **site**: site --check code validates nginx, Caddy, Dockerfile and rust blocks, and apps checks each deploy/ folder ([`a102d68b`](https://github.com/novis-lang/novis/commit/a102d68b81abb668d4cec63d2aa8f11ad545fc7e))
- **spreadsheet**: Reader::open takes a Core\Bytes::Source, a request body included ([`6f2d9be3`](https://github.com/novis-lang/novis/commit/6f2d9be3961b5c944ca04f35f95ae817e64f0525))
- **spreadsheet**: the reader has one CSV path, through Core\Csv::rows ([`46cc37ec`](https://github.com/novis-lang/novis/commit/46cc37ec5ead652c4a2be07fd99cade1ce8a385e))
- **stdlib**: Core\Hash, Core\Compress and Core\Storage::put read from every byte source ([`01fca0df`](https://github.com/novis-lang/novis/commit/01fca0dfd9910fef69959453c88ca7df114f09be))
- **stdlib**: Core\Json registers decodeEach and encodeEach with their cards ([`990f2590`](https://github.com/novis-lang/novis/commit/990f2590e6cc967af5d33958bddb8f92f1e00b79))
- **stdlib**: Core\Json::decodeEach reads one element at a time ([`fa934963`](https://github.com/novis-lang/novis/commit/fa9349631948549a5ea962bcef01ae4ca36049fa))
- **stdlib**: Core\Json::encodeEach writes an array or JSON Lines in pieces ([`459cd5d6`](https://github.com/novis-lang/novis/commit/459cd5d67001647f4a2bcf10fab9b3ba16878c93))
- **stdlib**: Core\Xml::reader reads every byte source one window at a time ([`16b25a0f`](https://github.com/novis-lang/novis/commit/16b25a0f05e1001b9e3592b3beb45c0b67f99532))
- **stdlib**: Core\Zip reads an archive by ranges from every byte source ([`81f8ac2a`](https://github.com/novis-lang/novis/commit/81f8ac2abc0574bbbcc81e242045231dca7ea90d))
- **stdlib**: a byte source reads a part forward, and decodeEach takes the forward source ([`053846ec`](https://github.com/novis-lang/novis/commit/053846eca75bfe108466cb786d2e9cc9a3c84a62))
- **stdlib**: a typed decode builds an object of scalar fields at its closing brace ([`9c5168f9`](https://github.com/novis-lang/novis/commit/9c5168f920bf0958e29d3be27ad9a5b45032b03b))
- **stdlib**: a typed decode builds every object at its closing brace ([`bc26f223`](https://github.com/novis-lang/novis/commit/bc26f2235c1d015d0849e680a3b9b94ec98dbc71))
- **stdlib**: one byte source reads a file, chunks and bytes ([`24f65922`](https://github.com/novis-lang/novis/commit/24f659220b73230903f5e98f40798f20348ae2e8))
- **types**: Core declares type aliases, and Core\Bytes::Source and Chunks exist ([`e5707179`](https://github.com/novis-lang/novis/commit/e57071797598c9444168e43c5f9292a5ae8872bb))
- **types**: Core\Json::decodeEach<mixed> type-checks and walks plain values ([`a377dc17`](https://github.com/novis-lang/novis/commit/a377dc1703e04b0ff5b847c5e94b27cfb932258f))
- **types**: a foreach over a written array with a typed binding says how to type its items ([`83c1e91c`](https://github.com/novis-lang/novis/commit/83c1e91c1fa812cde2d67bad11180436cf86ba6f))
- **types**: a request part, a body stream and a walk of tainted chunks carry taint ([`b5cd1a5f`](https://github.com/novis-lang/novis/commit/b5cd1a5fcb4853e92792f2f851302d7f2cc4c945))
- **vscode**: each /// doc comment line has a faint background in the Novis themes ([`260aa38b`](https://github.com/novis-lang/novis/commit/260aa38bd2551ca8bed5327c1205c5806548b672))
- **vscode**: the Novis themes draw brackets plainly, PhpStorm's method and variable colours, and boxless hints ([`882a9058`](https://github.com/novis-lang/novis/commit/882a9058090fa070ccc2d7d975d09fef37473e3d))
- **watchdog**: each sweep records how late it woke, and a time stop writes it for the proofs runner ([`a2906803`](https://github.com/novis-lang/novis/commit/a2906803ee7092ee3db0e3aff9fde42b61f5527a))
- **website**: N opens a speaker-notes window for a walkthrough ([`bef87bb1`](https://github.com/novis-lang/novis/commit/bef87bb1d182cbac4a3fe5eedfc8216d4dc3bfa4))
- **website**: a class page with no members has an introduction, and every class page names what returns it ([`3f5bb5e4`](https://github.com/novis-lang/novis/commit/3f5bb5e4c5a92b9de56c4502e4a65691cf6540b7))
- **website**: a gallery shows every walkthrough part in each of its states ([`4d545825`](https://github.com/novis-lang/novis/commit/4d5458251fb1eaab77ccc63ce377ad64d03d4225))
- **website**: a walkthrough caption is a bubble beside what it is about, read while the stage slows and the rest blurs ([`db394721`](https://github.com/novis-lang/novis/commit/db3947217b9bc4896f439d81120d79f504c6c49c))
- **website**: an interactive walkthrough of Core\Task::runAfterResponse, built from reusable parts ([`31515d9e`](https://github.com/novis-lang/novis/commit/31515d9ef34d3d7dd09d63d52aeeb5bae6314f3e))
- **website**: code takes the VS Code themes' colours, and the dev server restarts when a file the config reads changes ([`9e67d6c1`](https://github.com/novis-lang/novis/commit/9e67d6c183125a32138c5b0abc75bad3ca6b8855))
- **website**: every walkthrough page links its feature's reference pages ([`eab91ed3`](https://github.com/novis-lang/novis/commit/eab91ed3e6a646e1c98a2fcef1ed78f1ae3f0f3d))
- **website**: on a phone the walkthrough camera frames one part at a time ([`2230ad68`](https://github.com/novis-lang/novis/commit/2230ad68f5b4de6ff895f6566f8b9fcdf05d0bda))
- **website**: the front page has a carousel of walkthroughs that load on play ([`6bf7fef9`](https://github.com/novis-lang/novis/commit/6bf7fef96f99e4850f6fcacc76390bd4b40e231f))
- **website**: the phone header shows as many links as fit ([`facf6bc4`](https://github.com/novis-lang/novis/commit/facf6bc45a3a6c2054ac86fc4f125dc7416c54b2))
- **website**: the walkthrough "Page now, slow parts later" shows later and slotted ([`04d9cea3`](https://github.com/novis-lang/novis/commit/04d9cea3ec6efe91c7e01c3cfd84b5a1bc6d13a5))
- **website**: walkthroughs are a Guides group, and the header says Guides, Examples & Walkthroughs ([`18c61ae2`](https://github.com/novis-lang/novis/commit/18c61ae216c0bab4991a3108ad21164b468ba04f))

### Fixes

- **byte-sources**: the gate's reds from the byte source are fixed at their causes ([`9625b979`](https://github.com/novis-lang/novis/commit/9625b9799df81886f07c1d75fac6b2521460d741))
- **byte-sources**: the goal-end gates are green but the website's questions ([`4c38fde0`](https://github.com/novis-lang/novis/commit/4c38fde044fe67e1cc1bc3ae74b88e8f4ee27a52))
- **ci**: nv ci passes over a Release run cancelled behind another on its commit ([`cc76e4ac`](https://github.com/novis-lang/novis/commit/cc76e4ac66767dcf060ec4d96efb1bf11fb334f7))
- **ci**: nv ci watches every workflow that starts runs, so no red run goes unseen ([`e7934827`](https://github.com/novis-lang/novis/commit/e79348275f4de32c02e4d26bb72497c6265345a8))
- **cli**: nvs init checks only the folder it writes into, as nvs serve does ([`4366e437`](https://github.com/novis-lang/novis/commit/4366e4370da84577e5f54017aacf453d3d1d9c2d))
- **docker**: the smoke test copies its app into a volume on Windows, where a bind mount is world-writable ([`3e8b643d`](https://github.com/novis-lang/novis/commit/3e8b643d082c10779fec106ce57a25a053e79bdd))
- **errors**: a message a program sees names no rule id, tag number or slot ([`c0562a1d`](https://github.com/novis-lang/novis/commit/c0562a1d5cbbc26f037498c46409b1ec85e34c84))
- **examples**: text from a body stream and from a PDF is declared tainted ([`bc74e264`](https://github.com/novis-lang/novis/commit/bc74e2642240edae6a193ba7781f79ec8daf2246))
- **host**: a refused connect on macOS reports the refusal, not BrokenPipe ([`081f5974`](https://github.com/novis-lang/novis/commit/081f597409902e748db1005d141b38697999f2b3))
- **host**: a suspendable parse's resume and unwind are bracketed by a sanitizer fiber switch ([`634f091c`](https://github.com/novis-lang/novis/commit/634f091cbe22f323e2384a7e5d0d075c862a2db4))
- **html**: a sanitized answer starts with no BOM, and an adoption-agency move is parsed again ([`eb4153d9`](https://github.com/novis-lang/novis/commit/eb4153d98be67608df7ebcdf5b6f95d031d44851))
- **html**: a sanitized document that fostered a node is a fixed point ([`62e63198`](https://github.com/novis-lang/novis/commit/62e63198ab65ef80d7c2fb1be0dce1bc66901e94))
- **html**: the sanitizer parses in no-quirks mode, so `<p>a<table></p>` rebuilds to a fixed point ([`21528eff`](https://github.com/novis-lang/novis/commit/21528effa0646c08183f5a1eb26121aa7fc43e28))
- **html**: the serializer writes a CR as &#13; ([`bbfa6626`](https://github.com/novis-lang/novis/commit/bbfa662688b1ae28de57f52539501892521f865c))
- **http**: a reply body's walk takes from the front without moving the rest ([`04640cfc`](https://github.com/novis-lang/novis/commit/04640cfc26e821f810cac4795ed36d807da1ecfe))
- **limits**: a CPU raise from before the handler's entry does not stop the handler ([`f7f40eb1`](https://github.com/novis-lang/novis/commit/f7f40eb1636397bbed162b9bcd333c7f525f81dc))
- **limits**: a wall-time limit handler's slice is counted from its entry ([`cf009474`](https://github.com/novis-lang/novis/commit/cf009474e6639a8862a7bcfbd60675a62cc825c5))
- **lsp**: a comment offers nothing, and a doc line offers its tags and their targets ([`d947df7f`](https://github.com/novis-lang/novis/commit/d947df7fa7ab45a2012db67f7682b964132ecac5))
- **lsp**: a request with a later edit to its document queued is answered ContentModified ([`0f393976`](https://github.com/novis-lang/novis/commit/0f3939764d5a31f6d6abfa0278ce47f03c071ea8))
- **lsp**: a start answers requests before the workspace is indexed ([`8bfd5e22`](https://github.com/novis-lang/novis/commit/8bfd5e22b3f5b8b918b364b1ba39fc69546049ce))
- **markdown**: `~` and `~~` keep one lower bound each, so a `~~` with no opener leaves a `~` opener matchable ([`9edd84b4`](https://github.com/novis-lang/novis/commit/9edd84b466d8899ca980720b14976bf45f4ad32e))
- **markdown**: a CDATA section in a paragraph ends at the first `]]>` ([`a30beca3`](https://github.com/novis-lang/novis/commit/a30beca3b6b514797f8d20adc20df556ee1f0148))
- **markdown**: a CR an entity decodes to is written as LF ([`7f30cd83`](https://github.com/novis-lang/novis/commit/7f30cd837cca339aa57fad13e69168b74437ea19))
- **markdown**: a Live frees its state with the object, and a callback re-entering it throws ([`dbe3ab8b`](https://github.com/novis-lang/novis/commit/dbe3ab8b0d75aa60bde9cd4f1b24199075089171))
- **markdown**: a `\` in a link title is an escape, and a list item is no delimiter row ([`9378a955`](https://github.com/novis-lang/novis/commit/9378a95596a03e6dd44a4248148a9b6a916dbce6))
- **markdown**: a `\` that ends a header row is the cell's text ([`ce78e532`](https://github.com/novis-lang/novis/commit/ce78e532326cec2b63135901a85f67a9a383b8ec))
- **markdown**: a blank line that ends an HTML block loosens its list ([`ec06db20`](https://github.com/novis-lang/novis/commit/ec06db20ea0f1171ca965cb5e46bb30dd070b958))
- **markdown**: a closing tag may end on the next line ([`2cdcab4b`](https://github.com/novis-lang/novis/commit/2cdcab4be23ae02e74f4e31766536ff7271ec99a))
- **markdown**: a code block's language is read after its info string is decoded ([`a1f0c764`](https://github.com/novis-lang/novis/commit/a1f0c7646b057b6c9dae699fb22a44c228cb0d75))
- **markdown**: a delimiter row after spaces may be a list item ([`2d32fd04`](https://github.com/novis-lang/novis/commit/2d32fd049d5e46abea97af261e14c033a2da8237))
- **markdown**: a group after one the rebuild leaves empty starts the page ([`58a8254d`](https://github.com/novis-lang/novis/commit/58a8254d5e14c80e0b20c6afd7f0baf894983071))
- **markdown**: a header row indented four columns or more still starts a table ([`15d06a47`](https://github.com/novis-lang/novis/commit/15d06a474865a8bed60da6672decdc88f230fd7a))
- **markdown**: a header row that would be an empty list item starts a table ([`7c0b220b`](https://github.com/novis-lang/novis/commit/7c0b220b2f3386369e7f652f57c3312898377158))
- **markdown**: a lazy `===` line is part of a reference definition ([`734ccb35`](https://github.com/novis-lang/novis/commit/734ccb35a98b1a9df6d51ded4650f46d7d8bd433))
- **markdown**: a lazy line before a delimiter row is a header row ([`dffbfb86`](https://github.com/novis-lang/novis/commit/dffbfb869a53e6592b5737390f0359e3200d0043))
- **markdown**: a line indented four columns ends a table ([`ba21ac41`](https://github.com/novis-lang/novis/commit/ba21ac41a7cc187e4a04eb5ca42268b24249c7b1))
- **markdown**: a line that starts an HTML block of type 7 ends a table ([`0b3ca4b9`](https://github.com/novis-lang/novis/commit/0b3ca4b9962914408cc2894636b806b6e7997eef))
- **markdown**: a link label after an escaped `[` is text ([`1f62353b`](https://github.com/novis-lang/novis/commit/1f62353b8c6566293bd1011bf48b85742f244d09))
- **markdown**: a link title needs a space after its destination ([`ed3bd7f7`](https://github.com/novis-lang/novis/commit/ed3bd7f7b4697a7bb6bf7dfa4bd5fc8e4c624ff6))
- **markdown**: a list ends where a reference definition after it starts ([`740e0abe`](https://github.com/novis-lang/novis/commit/740e0abea5fdc58eb39f2a0d2f87b0b9286bc96d))
- **markdown**: a loose task item with nothing after its box has no paragraph ([`5429af7d`](https://github.com/novis-lang/novis/commit/5429af7d11b11c534d1c894628cdcab08ae91eec))
- **markdown**: a loose task item's box is written in front of its first paragraph ([`820d49fb`](https://github.com/novis-lang/novis/commit/820d49fbd47f11a84238add9b0125ab877114bec))
- **markdown**: a paragraph a table interrupts defines no reference ([`97224a30`](https://github.com/novis-lang/novis/commit/97224a30cbbfa8efc0d504bd5284058d16d882f6))
- **markdown**: a paragraph whose delimiter row made no table never becomes one ([`354bfb85`](https://github.com/novis-lang/novis/commit/354bfb85c9e8a014bb0c1340a50c7b94b17615cb))
- **markdown**: a parse of uncut text asks the memory limit first ([`e576e370`](https://github.com/novis-lang/novis/commit/e576e37007c366b4909e26f01a3c1a294b455549))
- **markdown**: a run of raw tags that never close costs linear time ([`4bec7d46`](https://github.com/novis-lang/novis/commit/4bec7d46032369a74142425fc2b0cd9d86fa3bec))
- **markdown**: a second blank line ends an empty list item ([`ddee5853`](https://github.com/novis-lang/novis/commit/ddee5853a4e42b46467778425b25075c2236a777))
- **markdown**: a segment is cut only at a line start ([`b8aa1191`](https://github.com/novis-lang/novis/commit/b8aa1191c56c99b0341cdfe5f2551451545717b9))
- **markdown**: a segment is cut where the text after it reads alone as in the whole ([`a5b2b137`](https://github.com/novis-lang/novis/commit/a5b2b137dbab12d9484c982f44acc73e92efe7e4))
- **markdown**: a setext underline under a lone task marker does not panic ([`05fc53b2`](https://github.com/novis-lang/novis/commit/05fc53b25f87b271cec3298558760e9598c85b2a))
- **markdown**: a tab between a task marker's brackets is text ([`d963408a`](https://github.com/novis-lang/novis/commit/d963408a37a0a2c987716cfcab5671f2d6c78f59))
- **markdown**: a tab ends an unquoted attribute value in raw HTML ([`23abbde8`](https://github.com/novis-lang/novis/commit/23abbde8b04d33b19e512cdbf69a8242c7c1709e))
- **markdown**: a tab-indented `>` does not continue a block quote ([`137fc24a`](https://github.com/novis-lang/novis/commit/137fc24a9571c897601e527f89ad5e21306e95e5))
- **markdown**: a task marker after four columns of tabs is code ([`c57f5d1c`](https://github.com/novis-lang/novis/commit/c57f5d1c3ca2a44d52b0810e1c67bccfd00cdbc6))
- **markdown**: an HTML block's end tag is matched in any case ([`6804edf7`](https://github.com/novis-lang/novis/commit/6804edf74b3e5c99a6d07d41b8d0a43bb22b0141))
- **markdown**: an angle autolink inside a link's text is written as text ([`b4f9ff87`](https://github.com/novis-lang/novis/commit/b4f9ff878b1a34ff26aef83b4205237e36c74d9e))
- **markdown**: an autolink's entities resolve, as cmark resolves them ([`b3f755d4`](https://github.com/novis-lang/novis/commit/b3f755d4710a488a1f6945794d59cd7c22254338))
- **markdown**: an escape inside `www.` or a scheme stops an autolink ([`2192f1d4`](https://github.com/novis-lang/novis/commit/2192f1d47e44bd276e286a293e57733ee8454039))
- **markdown**: an indented blank line keeps an empty list item open ([`a6585eda`](https://github.com/novis-lang/novis/commit/a6585edada31c27011556a80874e7c30f691d928))
- **markdown**: an inline link's title is the longest cmark reads ([`13740596`](https://github.com/novis-lang/novis/commit/13740596623a4206e2dbfb43c8d7137bb0455eb8))
- **markdown**: fromHtml drops a lone last break and cuts more emails ([`d76fd0a5`](https://github.com/novis-lang/novis/commit/d76fd0a5f96e5844debba9c040eb904cd533a5b8))
- **markdown**: fromHtml escapes a `!` right before a link ([`2d0fee0e`](https://github.com/novis-lang/novis/commit/2d0fee0ec86a65f74bfc475894159a601353dd51))
- **markdown**: fromHtml escapes a colon at the start of a line ([`9ba5124c`](https://github.com/novis-lang/novis/commit/9ba5124ccb437653af1a57bd4e229b3bd41863ee))
- **markdown**: fromHtml keeps a form feed as text ([`b4262c7d`](https://github.com/novis-lang/novis/commit/b4262c7d059c26e7db86aede202db508182a5b0e))
- **markdown**: fromHtml keeps text after a closed nested list tight ([`76fbb1fe`](https://github.com/novis-lang/novis/commit/76fbb1fe409a99b312784a01d47fc18c33e593c1))
- **markdown**: fromHtml writes a URL percent-encoded as the renderer writes it ([`9d7def29`](https://github.com/novis-lang/novis/commit/9d7def29b23ca008211268f36be693c2653035f2))
- **markdown**: fromHtml writes a code span of one space as ` ` ([`8a4cb7a2`](https://github.com/novis-lang/novis/commit/8a4cb7a280acc4bf1faf142cbc36a12ea87896a7))
- **markdown**: fromHtml writes a leading U+FEFF as an entity ([`9429a35c`](https://github.com/novis-lang/novis/commit/9429a35c0a4cb8a92ea059c8638ad5e0d1661885))
- **markdown**: fromHtml writes every line break a browser shows ([`a85a174a`](https://github.com/novis-lang/novis/commit/a85a174a93dee372a3328a8c2fe11a0ee47c4c55))
- **markdown**: fromHtml writes nested emphasis that parses back to the same nesting ([`9f43defc`](https://github.com/novis-lang/novis/commit/9f43defc6029f3482bb01d6d9adb795ed6461ac5))
- **markdown**: fromHtml writes nested lists on one line without a thematic break ([`9f233a7e`](https://github.com/novis-lang/novis/commit/9f233a7e9a30d6649e976677d80f8ff89964227e))
- **markdown**: fromHtml writes nothing for a list with no items ([`fb0a8053`](https://github.com/novis-lang/novis/commit/fb0a8053c72b9705dd4c2e27f780386366bafed0))
- **markdown**: fromHtml's Markdown reads back as the HTML it was written from ([`b4535b18`](https://github.com/novis-lang/novis/commit/b4535b18927118c65123d7a6a17a84ac9132ec93))
- **markdown**: fromHtml's www cut reads bytes, not a slice of the text ([`e6005b35`](https://github.com/novis-lang/novis/commit/e6005b35d37624caae8666a247bd259ed55370f0))
- **markdown**: inline raw HTML across lines drops each container marker ([`6aa0f087`](https://github.com/novis-lang/novis/commit/6aa0f0872845181e795d053c97ad526e4b08db03))
- **markdown**: raw HTML in an image's description is its source text in the `alt` ([`0a46b9b9`](https://github.com/novis-lang/novis/commit/0a46b9b91f6c0c3bf8c7c557217216606eafddfd))
- **markdown**: tables, task items and strikethrough read as GFM and cmark-gfm read them ([`912072ec`](https://github.com/novis-lang/novis/commit/912072ec0b0628007998bfdbcf92ecb466ee9389))
- **markdown**: text before the rebuild writes `"` as `&quot;` ([`6d7545e1`](https://github.com/novis-lang/novis/commit/6d7545e1b509c84c2ad1079b6c3f4921d0946882))
- **markdown**: the goal's gate is green ([`c56acc42`](https://github.com/novis-lang/novis/commit/c56acc428e595b998eeed2603a2a9ef7dfa8600f))
- **markdown**: toHtmlEach asks the memory limit before it reads each piece ([`73a87a8d`](https://github.com/novis-lang/novis/commit/73a87a8d8af27996905e8de041f8ab19ae5431e4))
- **markdown**: toHtmlEach keeps a double-escaped script open across group cuts ([`e31845c5`](https://github.com/novis-lang/novis/commit/e31845c58e1c35928fd13b432c6ae48cb86ac6bc))
- **metrics**: a gather never reads a core whose thread has ended ([`290a5237`](https://github.com/novis-lang/novis/commit/290a523784f9930ed30895d85d93fc40864837fd))
- **nv**: CONTRIBUTING.md lists nvs-fuzz-checks, and ci --check runs the layout check ([`3cec78f6`](https://github.com/novis-lang/novis/commit/3cec78f67dcf53815a30b4a7e2b29b9449604cc6))
- **nv**: `bun nv ci --watch --past` covers a fuzz leg that names several targets after a comma ([`aa90ad79`](https://github.com/novis-lang/novis/commit/aa90ad79103733ac2d068140a3d867ff43ea2cd4))
- **nv**: `bun nv deep`'s `fuzz-smoke` step is not killed while libFuzzer replays a grown corpus in silence ([`10a93a08`](https://github.com/novis-lang/novis/commit/10a93a0828604693f919ced8220ceace080f1595))
- **nv**: `bun nv deep`'s docker step gives the build a writable `target` inside the read-only source ([`a0d1aec6`](https://github.com/novis-lang/novis/commit/a0d1aec6ca6232fc7ffdd4d9fb5c9640f9d40c21))
- **nv**: links reads a source file's comments only, and skips vendor/ ([`3a409d8d`](https://github.com/novis-lang/novis/commit/3a409d8d0ead0cd7cc0bf74d28892b8da2c81698))
- **nv**: scaling --budget --write stores a new bench's share while another is over ([`65d01e61`](https://github.com/novis-lang/novis/commit/65d01e61e381718ea78f1eefb2cec342de8e4240))
- **pdf**: a fixed-height box taller than the room left continues on the next pages ([`8a45e985`](https://github.com/novis-lang/novis/commit/8a45e985dce9e2fe56440792eecaa4bda61d897b))
- **pdf**: a flex band taller than a page splits between its items' lines ([`3713e55c`](https://github.com/novis-lang/novis/commit/3713e55c87066a118061d906405688d3416975a7))
- **pdf**: a heading kept with a block taller than a page moves with that block's first lines ([`e833c6a6`](https://github.com/novis-lang/novis/commit/e833c6a63e9d2424c76ca8bd6f2982a7b7758f97))
- **pdf**: a line that floats leave no room starts below them ([`0f5f9fbd`](https://github.com/novis-lang/novis/commit/0f5f9fbd9023b340866d8472a7a1cdbb8ac5838f))
- **pdf**: a right-to-left table and flex row run from the right ([`8af3bc7e`](https://github.com/novis-lang/novis/commit/8af3bc7ea007516c6af73ec167fd3a19c3eacbf8))
- **pdf**: a table copies only its own cells, so tables nested 2000 deep end at the depth error ([`72252177`](https://github.com/novis-lang/novis/commit/7225217765b3f3d4c42d916c0ec1a38a53bab5fd))
- **pdf**: a table's header and footer are left off when no row fits with them ([`20cc89a9`](https://github.com/novis-lang/novis/commit/20cc89a9da2ca09d4417898cd81056c1942a3b8f))
- **pdf**: collapsed table borders resolve one border per edge by CSS 2.1 ([`98ea4028`](https://github.com/novis-lang/novis/commit/98ea40282df4b1f1d081176e9623e60ed7c23e2e))
- **pdf**: non-finite values are dropped and reported, var() resolves each property once, size-0 text is skipped ([`ed73be4d`](https://github.com/novis-lang/novis/commit/ed73be4d7d75edf7d75b2817df4f8dc7fcbed297))
- **pdf**: overflow clips, visibility hides, margins go negative, and list types are read ([`a253a7f1`](https://github.com/novis-lang/novis/commit/a253a7f1e6f36e3551042aa5ed14309fca368835))
- **pdf**: page counters restart, page selectors and media features are read or reported ([`42fa083b`](https://github.com/novis-lang/novis/commit/42fa083b1db22c8e46e5534d1cd95d70f15157e8))
- **pdf**: page sides follow the document's direction, and a forced break keeps the next margin ([`e1eb5d41`](https://github.com/novis-lang/novis/commit/e1eb5d41aaa67da5a09ecb9ee9f2f424d967093f))
- …and 58 more, in the full changes below.

### Performance

- **bench**: Core\Test's members are measured again on the completion's file read ([`9ae59789`](https://github.com/novis-lang/novis/commit/9ae5978922e473e64a68b54cf12e2b1092120cb5))
- **bench**: the comparison is recorded on the tree with the faster request path ([`972da656`](https://github.com/novis-lang/novis/commit/972da656aa131e2a1e947c578935157eef177d37))
- **bench**: the comparison's cases are recorded on the tree with one read per request ([`4ccbe86a`](https://github.com/novis-lang/novis/commit/4ccbe86a79038f024ca5aa9b277a2de28a9cf3e1))
- **bench**: the literals bench fills an html template, and three string benches declare their allocations ([`05a7f44d`](https://github.com/novis-lang/novis/commit/05a7f44db95aeced8721d98a484ebb98267a24fa))
- **byte-source**: a file is read into a buffer of its size, at most one read chunk ([`e73a6fcb`](https://github.com/novis-lang/novis/commit/e73a6fcb8e3f07e30e1fc341d9ed2a636ee1c6fa))
- **byte-sources**: every figure the byte source made stale is measured again ([`6bf83c94`](https://github.com/novis-lang/novis/commit/6bf83c94cbfa04a1389ace9ba55d67f877ceb974))
- **byte-sources**: the figures joined to byte_source.rs are measured again ([`c3719ad9`](https://github.com/novis-lang/novis/commit/c3719ad959d7bb0682f0cfa840ae68a261d8ae80))
- **check**: a class file's lender search walks its own project and reads each file once ([`62a91776`](https://github.com/novis-lang/novis/commit/62a917765aa2f8f54d3563de35d7371e4aac36a3))
- **check**: an autoloaded file's path is resolved once per compile and once per lender question ([`c8d86440`](https://github.com/novis-lang/novis/commit/c8d86440089be70e61ff31f2ceaf1c45439cb1ec))
- **config**: an uncached run resolves each settings path and its entry once per form ([`28aba995`](https://github.com/novis-lang/novis/commit/28aba995c8ff2481e57f46ce8d75c10df7735ff6))
- **host**: a request that keeps its default CPU limit never wakes the watchdog ([`f964813a`](https://github.com/novis-lang/novis/commit/f964813a5233a4ab8b5dbab83f9b3e2bea663856))
- **host**: a short read on Unix parks the next read without a recv ([`64976035`](https://github.com/novis-lang/novis/commit/649760357ac8bef60404622b8a09088a84839cd5))
- **host**: an outbound connect asks the zero-length write before SO_ERROR ([`5b2037df`](https://github.com/novis-lang/novis/commit/5b2037dfac90d226b3e1ca80eb8028bcca75421c))
- **html**: Core\Html's six figures are measured on the BOM and adoption-agency fix ([`0dead72b`](https://github.com/novis-lang/novis/commit/0dead72b3a6a9f45cf1d923fa9aef3f68cbbdc7d))
- **ir**: a bare integer placeholder joins as an integer part ([`670506f2`](https://github.com/novis-lang/novis/commit/670506f22d4bd1f8bb9f831dc9b5742fd6de5784))
- **lsp**: a cold workspace index costs a sixth of what it did ([`92d208d2`](https://github.com/novis-lang/novis/commit/92d208d21ced717dcb217e9f4b6af3d1df2f24ea))
- **lsp**: an index entry is analysed apart from the merge, and resolves its path once ([`09e9b51d`](https://github.com/novis-lang/novis/commit/09e9b51d102a267f7b273baa23bfea1a5523e33d))
- **lsp**: the editor parses each settings file once until it changes ([`9c8e2e99`](https://github.com/novis-lang/novis/commit/9c8e2e993b97843bd3ad9c73ae52adb38dd36e5f))
- **lsp**: the index settles on worker threads, and files each result in path order ([`cd620e16`](https://github.com/novis-lang/novis/commit/cd620e164b01c4565ed63c4ff9d2577f8abd6829))
- **nv**: bun nv fuzz runs a target on half the cores in fork mode ([`31d1ab81`](https://github.com/novis-lang/novis/commit/31d1ab814882887a0a65aefba54da531e51d452c))
- **pdf**: a table's rows are paged with suffix sums, so a longer table costs work in proportion ([`e4634c50`](https://github.com/novis-lang/novis/commit/e4634c50385183dbd450a757c864ecc71996903a))
- **pdf**: an image used many times in a document is resolved and decoded once ([`f8c95dc2`](https://github.com/novis-lang/novis/commit/f8c95dc242214ee907d2c6e756071efd5161956c))
- **pdf**: margin boxes read named strings, counters and running elements from a page index ([`4c581b3e`](https://github.com/novis-lang/novis/commit/4c581b3edbe8c5125fc82f4cb6734c678d4cbb25))
- **pdf**: the cascade tests an element only against selectors its id, classes or tag can match ([`89081b3a`](https://github.com/novis-lang/novis/commit/89081b3aef94b4783ec30410c5a0b9f50ab2cd3e))
- **proofs**: every stale stdlib perf figure is measured again on this tree ([`c7517507`](https://github.com/novis-lang/novis/commit/c7517507c310c550f9a3ff23bada82f0dda5bff9))
- **proofs**: the IO, Xml, Compress, Request and Mime classes are measured again ([`2ffccd6a`](https://github.com/novis-lang/novis/commit/2ffccd6a1dfa781e1a0786b602ea1e75e78c3c27))
- **proofs**: the members stage 4 touched and the escape and format members carry fresh records ([`cde06a13`](https://github.com/novis-lang/novis/commit/cde06a13e812f51bc923c6c4632e3ae7e7714e3d))
- **proofs**: the stream, flags and reflect members carry records taken after rustfmt ([`a603b742`](https://github.com/novis-lang/novis/commit/a603b742465851b3345e144cd7054a67e683631e))
- **queue**: the queue and JSON members carry fresh perf records ([`b84382ec`](https://github.com/novis-lang/novis/commit/b84382ec2f83f35f0854343c8c997c9e67269a85))
- **render**: an escaped text is scanned once to measure and once to write ([`755bf4df`](https://github.com/novis-lang/novis/commit/755bf4df62418d4927eb473d4298b4a68d41912c))
- **runtime**: a byte writer's write that fits its buffer asks the budget nothing ([`7b04f310`](https://github.com/novis-lang/novis/commit/7b04f310528dcfb1b3b5b18d16483a0bc0467996))
- **runtime**: an integer placeholder writes its digits without Rust's formatter ([`f837844b`](https://github.com/novis-lang/novis/commit/f837844b20e977472c19eae2228ef9077963343b))
- **server**: Core\Response::sendJson's body is the encoder's chunks and peaks at the document plus one chunk ([`f4dc58dd`](https://github.com/novis-lang/novis/commit/f4dc58dd760fce207667d525e6e87afebb548dee))
- **spreadsheet**: custom formats, long format codes and whole-column references cost linear work ([`4e38a9cc`](https://github.com/novis-lang/novis/commit/4e38a9cc181f1e05a1b915dc77537f634d161aec))
- **stdlib**: 56 Core\Json, Core\Request, Core\Response, Core\Script and Core\Test records are measured again ([`a29c3d4c`](https://github.com/novis-lang/novis/commit/a29c3d4c1e3492f6ec4ee92b2e2ad2a0a7052a13))
- **stdlib**: Core\Json's encoder allocates nothing per element and peaks at twice the document ([`486b65e4`](https://github.com/novis-lang/novis/commit/486b65e4c87dba5863c575b291fa2bccc1514871))
- **stdlib**: Core\Response::sendJson hands the encoder's buffer to the body ([`7f05c071`](https://github.com/novis-lang/novis/commit/7f05c071e587beb1e16bd769d15b7cec80129f72))
- **stdlib**: Core\Str is measured again after find_counted ([`8df6864d`](https://github.com/novis-lang/novis/commit/8df6864d1fe64f880e60b1983df175e3fc17d559))
- **stdlib**: Core\Test's assertCount, assertEquals and assertNull ramp to a batch where their counts agree ([`ac16c795`](https://github.com/novis-lang/novis/commit/ac16c79512cb68d073b223d1b85e452bd54cc310))
- **stdlib**: Core\Test's perf records are measured on the test.rs that answers a sendFile response ([`bcd795c5`](https://github.com/novis-lang/novis/commit/bcd795c5fa68d450ba4b293f4d39133a621d08d2))
- **stdlib**: a Core instance finds its descriptor by the class's address ([`35745036`](https://github.com/novis-lang/novis/commit/3574503695d1a8f4e0015ee91cfbd33ec6926e90))
- **stdlib**: a request body with a declared length is read into one buffer of that length ([`9bcf85a1`](https://github.com/novis-lang/novis/commit/9bcf85a1ac8bd11d251f02aed0965a739031c7fa))
- **stdlib**: decodeEach and encodeEach each have a bench whose ladder holds memory flat to 256 MiB ([`81ca7312`](https://github.com/novis-lang/novis/commit/81ca73122d929df1543adc2a8c2096650d5bf74b))
- **stdlib**: every JSON member states its peak per document byte, and its size ladder is recorded flat ([`793ef0da`](https://github.com/novis-lang/novis/commit/793ef0daea3ce3fd1169c89f27ce9595624f7233))
- **stdlib**: the JSON members' size ladders grow the document in bytes from 1 KiB ([`59f53faa`](https://github.com/novis-lang/novis/commit/59f53faa1ca7af29c2e270237494f292e526f1a9))
- **stdlib**: the JSON reference ladder times the free apart and prints serde_json's own encode ([`e3edb8a4`](https://github.com/novis-lang/novis/commit/e3edb8a44a87c76ce0cd208326537f3b3cdddd13))
- **stdlib**: the typed JSON readers are measured again and declare their allocation counts ([`c60ce6a4`](https://github.com/novis-lang/novis/commit/c60ce6a4d6cdb4d2d248b03eb99a1672b7e5b202))
- **test**: a directory of programs reads each file once ([`6c13c339`](https://github.com/novis-lang/novis/commit/6c13c3390800d3caed715c2e70a93a70922eb771))
- **test**: a directory of programs resolves only the files another one requires ([`5e53c0ad`](https://github.com/novis-lang/novis/commit/5e53c0ada37a68c95f601d9927238dd42f304759))

### Formatter

- **fmt**: io, otlp and the limits tests are formatted by rustfmt ([`c0ff7183`](https://github.com/novis-lang/novis/commit/c0ff718328a47c6c081f6e73f4d0336e4d19a5cf))
- **fmt**: the goal's earlier slices are in rustfmt's layout ([`ebc4ac9f`](https://github.com/novis-lang/novis/commit/ebc4ac9fd1941fc5dd8137266bd63318159ef4fa))
- **fmt**: the parallel index's files are in rustfmt's layout ([`cc9bfb2b`](https://github.com/novis-lang/novis/commit/cc9bfb2bae2b01649b45a6fa6588114bc7bfc936))
- **fmt**: the typed-parts join and its lowering are formatted as rustfmt writes them ([`5c238d3c`](https://github.com/novis-lang/novis/commit/5c238d3c02f2259e7f31b885f09dad176d6661c8))
- **fmt**: the watchdog policy case is formatted by rustfmt ([`6560a9b5`](https://github.com/novis-lang/novis/commit/6560a9b5ea6170ac847574404401e2094860776f))

### Internal

463 further commits: docs (268), test (101), chore (72), build (12), refactor (6), wip (4).

[Full changes](https://github.com/novis-lang/novis/compare/v0.0.2...v0.0.3) — 772 commits.

## [0.0.2] - 2026-11-03

### Features

- **lsp**: a body-only edit of an open file re-queues no reader ([`84172184`](https://github.com/novis-lang/novis/commit/84172184433eeea9ba51f4fac6495dd294a4dda4))
- **lsp**: a file is parsed again only when its text changed ([`207a0cd4`](https://github.com/novis-lang/novis/commit/207a0cd4674b468c6ce2b814c176108e9db15a4a))
- **lsp**: the editor checks only the bodies whose inputs changed, against one session interner ([`4e0674e8`](https://github.com/novis-lang/novis/commit/4e0674e8cce327d17c3459ba314885c6e3f1f4b4))
- **lsp**: the symbol index is kept on disk, and a start analyses only its stale entries ([`59eb4b7f`](https://github.com/novis-lang/novis/commit/59eb4b7f4cd60f171137a0d99c0be431644039c2))
- **site**: the website counts page views with a cookieless Matomo on stats.novis-lang.org ([`da19c63e`](https://github.com/novis-lang/novis/commit/da19c63e1091ffe261a879a791b9905ee189af8a))
- **tools**: NVS_PROOF_TIMES writes each proof program's wall time, slowest first ([`f62d0639`](https://github.com/novis-lang/novis/commit/f62d063984e5a5c7e32209606169a6b65c2581d3))
- **types**: a check walks the bodies of a chosen set of files and folds every other file's cached output ([`297f9356`](https://github.com/novis-lang/novis/commit/297f935629565bc0a81299be015467c5845f5cf2))
- **vscode**: the nvs.path setting links the download and the release page ([`1e6737b7`](https://github.com/novis-lang/novis/commit/1e6737b7c6240011c979b7b0403061f194176421))

### Fixes

- **cli**: nvs run's stop cancels a queue worker still opening its connection ([`63a6861d`](https://github.com/novis-lang/novis/commit/63a6861d44bb8588bf152a90baf48dc67468f310))
- **cli**: nvs run's stop cancels a queue worker still opening its connection again ([`45e4ac4c`](https://github.com/novis-lang/novis/commit/45e4ac4c7c3db5e521e098171b3359f877455f2a))
- **cli**: nvs run's stop no longer cancels a queue worker still opening its connection ([`cb931f1e`](https://github.com/novis-lang/novis/commit/cb931f1efaded760478f1e2e75b98f081f5cabde))
- **goals**: incremental-index's named checks run the tests they name ([`fa8b07a3`](https://github.com/novis-lang/novis/commit/fa8b07a3b628d191997883063d477b132dc9e4d0))
- **host**: a cancelled task unwinds without a crash in Windows' optimized builds ([`6b0bc591`](https://github.com/novis-lang/novis/commit/6b0bc591ce0f793bf528233e8496b34fd34fffae))
- **host**: the slice clock wakes on time on macOS, so a group's deadline is read before the CPU stop ([`48879136`](https://github.com/novis-lang/novis/commit/488791366020cd1f43d05e9a4b11898cceb2674b))
- **lsp**: the editor types a program against the built-in components ([`35d3753f`](https://github.com/novis-lang/novis/commit/35d3753fe6f2e0c5235303120366468eac5096d2))
- **nv**: a release judge reads build.yml's legs at the run's commit ([`60bf5449`](https://github.com/novis-lang/novis/commit/60bf5449fbce929d6f196fe8ea6b5484ade31214))
- **nv**: embedded text runs no platform matrix ([`0d9eda6a`](https://github.com/novis-lang/novis/commit/0d9eda6a7ee33fa769c90fb421b8fabe82854f4d))
- **nv**: the code lane covers every input the binary is built from ([`b5a12569`](https://github.com/novis-lang/novis/commit/b5a12569b6185c7afe4e5a8d3a89bafcdaeb8f55))
- **release**: a release binary names the commit it was built from, without -dirty ([`4ce8a689`](https://github.com/novis-lang/novis/commit/4ce8a6893fc6951470870f022d7f63d757600a98))
- **release**: publish fetches the committed lock before --apply bumps the version ([`53c7b504`](https://github.com/novis-lang/novis/commit/53c7b504e968ddaaac27b108149747d5db811e21))
- **runtime**: a Serialize payload refused partway frees every object decode built ([`4b8503ca`](https://github.com/novis-lang/novis/commit/4b8503ca80d7fb8ee67c02f4768bf0dfebcb3ee8))
- **site**: the front page names the site Novis-Lang to search engines ([`1684a158`](https://github.com/novis-lang/novis/commit/1684a1580b6c9026d58ed5237ff4ee83fce9e5fa))
- **site**: the front page's search questions are stamped against its new head ([`383af5ab`](https://github.com/novis-lang/novis/commit/383af5abc45d4659f0e35cdd722c338960196ae8))
- **site**: the hero slogan says SQL injection does not compile ([`d5294d15`](https://github.com/novis-lang/novis/commit/d5294d15a7339ff03c827c29e37b5ecf680cf074))
- **site**: the hero slogan says SQL injection is blocked, so it never reads as NoSQL injection ([`72b8c974`](https://github.com/novis-lang/novis/commit/72b8c9749abe6095f90bb4765f11c93c23c87f59))
- **spreadsheet**: the tests read back through calamine 0.38, clear of RUSTSEC-2026-0436 ([`56f215bb`](https://github.com/novis-lang/novis/commit/56f215bb0a1fe129b0e47fdf4bf1d887726f63bc))
- **types**: a per-file table part inherits the provenance switch and never turns it on ([`a35771e7`](https://github.com/novis-lang/novis/commit/a35771e7ca124c25619eb2b5c88d7c29dded36d3))
- **website**: the sidebar opens with the current page's entry in view ([`2dfacf60`](https://github.com/novis-lang/novis/commit/2dfacf6099c8f4c6068b1be838b5ced38f1f31df))

### Performance

- **lsp**: an answer waits for the open document, never for the index ([`e5b77942`](https://github.com/novis-lang/novis/commit/e5b7794256c67ea741d1f4ffac795ed65fc8b757))

### Internal

55 further commits: docs (24), build (10), test (10), chore (8), wip (2), refactor (1).

[Full changes](https://github.com/novis-lang/novis/compare/v0.0.1...v0.0.2) — 84 commits.

## [0.0.1] - 2026-11-02

This is the first release of Novis.

Novis is the programming language for web applications and the command line. You can build a
business app, a website, an API or any other web service with it. The tools that a modern web
application needs are built in.

- **Input is tainted.** Text from a request must be checked or escaped before it reaches a
  database, a shell or a page.
- **Every request on its own.** Each request has its own memory. When one request crashes, the
  others keep running.
- **One program.** `nvs` runs your code, serves web requests, runs your tests and formats your files.
- **Compiled to machine code.** Each file is compiled the first time it is needed. You never run a
  build step.

### Pre-Alpha

Novis is Pre-Alpha. Any release can change the language, and Novis is not ready for production use.

### Install

Download the archive for your system from the files below. Each archive contains the `nvs` program.
Put `nvs` on your `PATH`, then run `nvs --version` to check it. `SHA256SUMS` lists the checksum of
every file.

You can also use the Docker image:

```sh
docker pull ghcr.io/novis-lang/novis:0.0.1
```

The editor extension for VS Code is `nvs-0.0.1.vsix`, in the files below. In VS Code, open the
Extensions view and choose **Install from VSIX...**.

### Read more

- [Install Novis](https://novis-lang.org/install/)
- [The roadmap](https://novis-lang.org/in-depth/roadmap/): the work that is planned next.
- [What changed](https://novis-lang.org/in-depth/what-changed/): what is new in Novis.
