Builds the full URL of one of your routes. `Core\Router::urlAbsolute` works like `Core\Router::url`:
you give it the method that has the `#[Route]`, such as `Articles::show`, and an array of values. The
result has the origin of your site in front, for example `https://www.example.com/articles/42`. A
route with no captures needs no values: `Core\Router::urlAbsolute(Pages::home)`.

You need a full URL wherever the link is read outside your site: in an email, a sitemap, or a
message to another service.

The origin is the `origin` setting of the `[[server.mount]]` block in `nvs.toml` that serves the
request. Without that setting, it is the `origin` of the `[[app]]` block. It never comes from the
`Host` header of a request, so a visitor cannot change the site that your links point to. If no
origin is set, the call throws a `RuntimeError`.

The examples show a link with and without the origin, a sitemap, and a link in an email.
