//! `rule:http-server/a-canonical-mount-breaks-a-tie` and
//! `rule:routing/link-carries-the-mount-prefix` under `nvs serve`, from outside
//! the process: two modules, `Blog` and `Shop`, each link to a route of the
//! other through the `links` feature of `rule:programs/autoload`, and the
//! built server picks the mount each link goes through.
//!
//! The table has three blocks. A `scan` mounts every module at
//! `/base/{1:lower}` with an origin, a second block mounts `Shop`'s entry again
//! at `/shop.second`, and a third mounts it on the host `shop.example.com`.
//! Both modules share one entry file byte for byte, and their routes live
//! under `src/`, where the other module reads them for links only. One case
//! gives `Blog` an entry of its own that also adds `code` to `Shop`'s folder,
//! and one checks a program whose own folder has no `links`.
//!
//! The harness is `per_mount_config.rs`'s, with the request's `Host` header
//! chosen per request. The program lives under `CARGO_TARGET_TMPDIR`, inside
//! the build directory, and is removed when its [`Server`] is dropped.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use nvs_test::serve::{POLL, Served};

/// How long one poll has to see the answer it waits for.
const BOUND: Duration = Duration::from_secs(30);

/// The configuration: the three blocks the module docs name.
const CONFIG: &str = r#"[mode]
default = "development"

[server]
root = "."

[[server.mount]]
scan = "*/public/index.nvs"
prefix = "/base/{1:lower}"
origin = "https://www.example.com"

[[server.mount]]
prefix = "/shop.second"
entry = "Shop/public/index.nvs"

[[server.mount]]
host = "shop.example.com"
entry = "Shop/public/index.nvs"
origin = "https://shop.example.com"
"#;

/// The entry both modules share: its own folder with code, routes and links,
/// every module's folder with links alone, and a gate that lets every request
/// through and prints what failed.
const ENTRY: &str = r"<?nvs
autoload('../src', {prefix: 'Framework\{..}', code: true, routes: true, links: true});
autoload('../../*/src', {prefix: 'Framework', links: true});

class Open implements Core\Router\Gate
{
    public function allows(Core\Router\Match $route): bool
    {
        return true;
    }

    public function refused(Core\Router\Refusal $reason, ?Core\Router\Match $route): void
    {
        echo 'refused';
    }

    public function failed(?Core\Router\Match $route, ?Throwable $error): void
    {
        echo 'failed: ', $error?->message ?? 'no error';
    }
}

Core\Router::dispatch(new Open());
";

/// `Blog`'s one route. It prints its own link and its link to `Shop`'s route.
const POST: &str = r"<?nvs
namespace Framework\Blog\View;

use Framework\Shop\View\Index;

class Post
{
    #[Core\Route(path: '/post/{id}', method: Core\Http\Method::Get)]
    #[Core\Access(allow: Core\Audience::Public)]
    public static function show(int $id): void
    {
        echo Core\Router::url(Post::show, ['id' => $id]), ' ', Core\Router::url(Index::show, ['id' => 3]);
    }
}
";

/// `Shop`'s one route. It prints its own link and its link to `Blog`'s route.
const INDEX: &str = r"<?nvs
namespace Framework\Shop\View;

use Framework\Blog\View\Post;

class Index
{
    #[Core\Route(path: '/item/{id}', method: Core\Http\Method::Get)]
    #[Core\Access(allow: Core\Audience::Public)]
    public static function show(int $id): void
    {
        echo Core\Router::url(Index::show, ['id' => $id]), ' ', Core\Router::url(Post::show, ['id' => 5]);
    }

    public static function title(): string
    {
        return 'shop';
    }
}
";

/// `Blog`'s entry when it also runs `Shop`'s code: a third line adds `code` to
/// `Shop`'s folder, which the glob already gives `links`.
const BLOG_USING_SHOP: &str = r"<?nvs
autoload('../src', {prefix: 'Framework\{..}', code: true, routes: true, links: true});
autoload('../../*/src', {prefix: 'Framework', links: true});
autoload('../../Shop/src', {prefix: 'Framework\Shop', code: true});

class Open implements Core\Router\Gate
{
    public function allows(Core\Router\Match $route): bool
    {
        return true;
    }

    public function refused(Core\Router\Refusal $reason, ?Core\Router\Match $route): void
    {
        echo 'refused';
    }

    public function failed(?Core\Router\Match $route, ?Throwable $error): void
    {
        echo 'failed: ', $error?->message ?? 'no error';
    }
}

Core\Router::dispatch(new Open());
";

/// `Blog`'s route when it runs `Shop`'s code: it calls a method of `Shop`'s
/// class, then links to that class's route.
const POST_USING_SHOP: &str = r"<?nvs
namespace Framework\Blog\View;

use Framework\Shop\View\Index;

class Post
{
    #[Core\Route(path: '/post/{id}', method: Core\Http\Method::Get)]
    #[Core\Access(allow: Core\Audience::Public)]
    public static function show(int $id): void
    {
        echo Index::title(), ' ', Core\Router::url(Index::show, ['id' => 3]);
    }
}
";

/// A running `nvs serve` over the two modules in their own directory.
///
/// Dropping it stops the process and removes the directory.
struct Server {
    served: Served,
    /// The private data folder `nvs serve` is given.
    _data: nvs_repo::Scratch,
}

impl std::ops::Deref for Server {
    type Target = Served;

    fn deref(&self) -> &Served {
        &self.served
    }
}

impl Server {
    /// Writes the two modules and [`CONFIG`] into a fresh directory named for
    /// `case`, and starts `nvs serve` there on a free loopback port.
    ///
    /// # Panics
    ///
    /// When the process cannot start, or does not print its `listening on`
    /// line within [`nvs_test::serve::BOOT`]; the message carries what it wrote to standard
    /// error.
    fn start(case: &str) -> Self {
        Self::start_with(case, ENTRY, POST)
    }

    /// [`Self::start`] with `Blog`'s entry and its route file replaced by
    /// `blog_entry` and `post`.
    fn start_with(case: &str, blog_entry: &str, post: &str) -> Self {
        let dir = project(case);
        for (path, text) in [
            ("nvs.toml", CONFIG),
            ("Blog/public/index.nvs", blog_entry),
            ("Shop/public/index.nvs", ENTRY),
            ("Blog/src/View/Post.nvs", post),
            ("Shop/src/View/Index.nvs", INDEX),
        ] {
            write_file(&dir.join(path), text);
        }

        let data = nvs_repo::scratch_private("nvsdata");
        let served = Served::spawn(
            Command::new(env!("CARGO_BIN_EXE_nvs"))
                .arg("--data")
                .arg(&*data)
                .arg("serve")
                .args(["--listen", "127.0.0.1:0"])
                .current_dir(&dir),
            dir,
        );
        Self {
            served,
            _data: data,
        }
    }

    /// One `GET` of `path` with `host` as its `Host` header, on a connection
    /// of its own. Returns the status and the body.
    ///
    /// # Panics
    ///
    /// When the server does not answer, or answers something that is not HTTP.
    fn get(&self, host: &str, path: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(self.addr)
            .unwrap_or_else(|error| panic!("{} does not answer: {error}", self.addr));
        stream
            .set_read_timeout(Some(BOUND))
            .expect("a read timeout is set");
        write!(stream, "GET {path} HTTP/1.0\r\nHost: {host}\r\n\r\n").expect("the request is sent");
        let mut raw = Vec::new();
        stream
            .read_to_end(&mut raw)
            .unwrap_or_else(|error| panic!("the answer to `{path}` was cut off: {error}"));
        let text = String::from_utf8_lossy(&raw);
        let (head, body) = text
            .split_once("\r\n\r\n")
            .unwrap_or_else(|| panic!("the answer to `{path}` has no header block: {text}"));
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse().ok())
            .unwrap_or_else(|| panic!("the answer to `{path}` has no status: {head}"));
        (status, body.to_owned())
    }

    /// Polls `path` on `host` until it answers `200`, and returns its body.
    ///
    /// # Panics
    ///
    /// When [`BOUND`] runs out first. The message names the last answer and
    /// what the server wrote to standard error.
    fn body(&self, host: &str, path: &str) -> String {
        let started = Instant::now();
        loop {
            let (status, body) = self.get(host, path);
            if status == 200 {
                return body;
            }
            if started.elapsed() > BOUND {
                let said = self.said();
                panic!(
                    "`{path}` on `{host}` did not answer `200` within {BOUND:?}; the last \
                     answer was {status} {body:?}, and the server wrote: {said}"
                );
            }
            thread::sleep(POLL);
        }
    }
}

/// A fresh, empty directory for `case`, under the build directory.
fn project(case: &str) -> std::path::PathBuf {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("links-{case}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Writes `text` to `path`, creating any directory it needs.
fn write_file(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("the file's directory is created");
    }
    std::fs::write(path, text).unwrap_or_else(|error| {
        panic!("`{}` could not be written: {error}", path.display());
    });
}

/// The first step: both modules are rows of one `scan`, so each links to the
/// other through the shared `/base` prefix. Neither takes `Shop`'s second
/// mount or its host mount.
// covers: tools:server/links-between-modules
#[test]
fn two_scanned_modules_link_through_the_shared_prefix() {
    let server = Server::start("scan");
    assert_eq!(
        server.body("localhost", "/base/blog/post/5"),
        "/base/blog/post/5 /base/shop/item/3",
        "`Blog` did not link to `Shop` inside the scan"
    );
    assert_eq!(
        server.body("localhost", "/base/shop/item/3"),
        "/base/shop/item/3 /base/blog/post/5",
        "`Shop` did not link to `Blog` inside the scan"
    );
}

/// A second mount of `Shop`'s entry links to its own routes under its own
/// prefix. Its link to `Blog` takes the one row on the same host.
// covers: tools:server/links-between-modules
#[test]
fn a_link_inside_a_second_mount_of_one_entry_stays_in_that_mount() {
    let server = Server::start("second");
    assert_eq!(
        server.body("localhost", "/shop.second/item/7"),
        "/shop.second/item/7 /base/blog/post/5",
        "the second mount's own link left it, or its link to `Blog` missed"
    );
}

/// The third step: under its host mount, `Shop` has no `Blog` row in its
/// block or on its host, so its link to `Blog` is absolute with the origin of
/// the row that serves `Blog`. Its own link stays a path.
// covers: tools:server/links-between-modules
#[test]
fn a_link_to_a_module_on_another_host_carries_its_origin() {
    let server = Server::start("host");
    assert_eq!(
        server.body("shop.example.com", "/item/3"),
        "/item/3 https://www.example.com/base/blog/post/5",
        "the link to `Blog` on another host did not carry its origin"
    );
}

/// `Shop`'s folder has `links` and no `routes` in `Blog`'s program, so
/// `Blog`'s link to it goes to the mount that serves `Shop`.
// covers: tools:server/links-between-modules
#[test]
fn a_link_to_a_folder_with_links_and_no_routes_goes_to_another_mount() {
    let server = Server::start("elsewhere");
    let body = server.body("localhost", "/base/blog/post/5");
    assert_eq!(
        body.split_once(' ').map(|(_, other)| other),
        Some("/base/shop/item/3"),
        "the link to `Shop` did not go to `Shop`'s mount: {body}"
    );
}

/// A folder with `code` and `routes` and no `links`: a link to its own route
/// does not compile, and the fix writes `links: true` beside `routes: true`.
// covers: tools:server/links-between-modules
#[test]
fn a_link_to_an_own_route_without_links_does_not_compile() {
    let dir = project("unlinked");
    write_file(&dir.join("nvs.toml"), "[mode]\ndefault = \"development\"\n");
    write_file(
        &dir.join("App/public/index.nvs"),
        "<?nvs\nautoload('../src', {prefix: 'App', code: true, routes: true});\n\n\
         echo Core\\Router::url(App\\Post::show, ['id' => 5]);\n",
    );
    write_file(
        &dir.join("App/src/Post.nvs"),
        "<?nvs\nnamespace App;\n\nclass Post\n{\n    \
         #[Core\\Route(path: '/post/{id}', method: Core\\Http\\Method::Get)]\n    \
         #[Core\\Access(allow: Core\\Audience::Public)]\n    \
         public static function show(int $id): void\n    {\n        echo $id;\n    }\n}\n",
    );
    let data = nvs_repo::scratch_private("nvsdata");
    let output = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .args(["check", "index.nvs"])
        .current_dir(dir.join("App/public"))
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let _ = std::fs::remove_dir_all(&dir);
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!output.status.success(), "the link compiled: {said}");
    assert!(said.contains("E0344"), "the link was not E0344: {said}");
    assert!(
        said.contains("links: true"),
        "the report does not say to add `links: true`: {said}"
    );
}

/// `Blog`'s own folder has `routes` and `links`, so its link to its own route
/// stays in its own mount.
// covers: tools:server/links-between-modules
#[test]
fn a_link_to_an_own_route_with_links_stays_in_the_program() {
    let server = Server::start("own");
    let body = server.body("localhost", "/base/blog/post/5");
    assert_eq!(
        body.split_once(' ').map(|(own, _)| own),
        Some("/base/blog/post/5"),
        "`Blog`'s link to its own route left its mount: {body}"
    );
}

/// `Blog` adds `code` to `Shop`'s folder, which already has `links`: `Blog`
/// runs `Shop`'s method, and its link to `Shop`'s route still goes to the
/// mount that serves `Shop`.
// covers: tools:server/links-between-modules
#[test]
fn a_folder_with_code_and_links_runs_its_code_and_links_elsewhere() {
    let server = Server::start_with("code-and-links", BLOG_USING_SHOP, POST_USING_SHOP);
    assert_eq!(
        server.body("localhost", "/base/blog/post/5"),
        "shop /base/shop/item/3",
        "`Blog` did not run `Shop`'s code and link to `Shop`'s mount"
    );
    assert_eq!(
        server.body("localhost", "/base/shop/item/3"),
        "/base/shop/item/3 /base/blog/post/5",
        "`Shop`'s own links changed when `Blog` ran its code"
    );
}
