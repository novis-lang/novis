---
summary: what the compiler knows about the whole program — every class that matches a query, found at compile time, each able to create an object of its class — and the one thing only the host knows, its identity
keywords: classes, FoundClass, create, list classes, classes that implement an interface, plugin discovery, registry, autoload, enumerate implementors, service locator, hasMethod, declares, withAttribute, inNamespace, alsoIs, attributes of discovered classes, routes of every page, program id, build id, deployment fingerprint, cache busting, asset version, revision hash
---

`Core\Program::classes<T>()` returns every class of the program that is a `T`. `T` is an interface or a
class. Novis finds the classes when it compiles the program, so nothing is searched while it runs. The
list is sorted by full class name. An abstract class is not in it. A class under an `autoload` folder
is found when that folder has `discoverable: true`, even when no `require` names its file.

Each row is a `Core\Program\FoundClass`. `$class->name` is the full class name, and `$class->create()`
creates a new object of the class, typed `T`. A second type argument gives `create()` its parameters:
`classes<Tab, callable(Db): Tab>()` gives `$class->create($db)`. Novis checks every listed constructor
against those arguments when it compiles the program.

Filters go in braces after the type, and a class must match all of them:
`classes<Page>({ inNamespace: 'App\Admin', withAttribute: Core\Route::class })`. The filters are
`hasMethod`, `declares`, `withAttribute`, `inNamespace` and `alsoIs`. Each value is written directly in
the call. With `withAttribute`, each row also has `matches`: every place the attribute is written on
the class, with its values. A framework finds its pages and their routes in one call this way.

`Core\Program::id()` is the other member, and the only one here that runs. It answers this program's
identity: `BLAKE3` over every compiled unit's content hash, in program order, folded with the digest of the
environment they were compiled for — so the same code on the same host answers the same 64 lowercase hex
characters on every run, and any edit to any file in the program answers something else. All 32 bytes are
returned; take a prefix if a shorter one is wanted, because a caller handed eight characters cannot get the
other fifty-six back. It is computed once, before the program starts, so calling it in a loop costs nothing.
Use it to bust a cache, version an asset URL, or tell one deployment's log lines from another's — it is a
digest, so it is safe to echo and reveals no source, though a reader who watches it learns when the
deployment last changed. It cannot be a constant: writing the id directly into a file would change that
file's bytes, and so the id it just wrote down.

```nvs file=lib/Greeter.nvs
<?nvs
namespace App;

interface Greeter
{
    public function greet(): string;
}
```
```nvs file=lib/Formal.nvs
<?nvs
namespace App;

class Formal implements Greeter
{
    public function greet(): string
    {
        return 'Good day.';
    }
}
```
```nvs file=lib/Casual.nvs
<?nvs
namespace App;

class Casual implements Greeter
{
    public function greet(): string
    {
        return 'Hey!';
    }
}
```
```nvs
<?nvs
autoload('./lib', { prefix: 'App', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true });

var $greeters = Core\Program::classes<App\Greeter>();
echo 'found ', Core\Arr::count($greeters), "\n";
foreach ($greeters as var $class) {
    echo $class->name, ': ', $class->create()->greet(), "\n";
}

// The id is a digest of these very files, so no example can print it and stay
// reproducible. Its shape is what holds from run to run.
string $id = Core\Program::id();
echo 'id is ', Core\Str::length($id), ' characters, and stable within the run: ', Core\Program::id() == $id ? 'yes' : 'no', "\n";
```
```output
found 2
App\Casual: Hey!
App\Formal: Good day.
id is 64 characters, and stable within the run: yes
```
