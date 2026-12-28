Builds the full URL of one of your routes. `Core\Router::urlAbsolute` works like `Core\Router::url`:
you give it the method that has the `#[Route]`, such as `Articles::show`, and an array of values.
The values fill the captures, the parts of the path in braces such as `{id}`. A route without
captures needs no values: `Core\Router::urlAbsolute(Pages::home)`.

The result starts with the origin of your site. An origin is the scheme and the host, such as
`https://www.example.com`. So the result is, for example, `https://www.example.com/articles/42`.

You need a full URL wherever the link is read outside your site: in an email, a sitemap, or a
message to another service.

You set `origin` in `nvs.toml`. In an `[[app]]` block, it is for your program. In a
`[[server.mount]]` block, it is for one path or host of your server, and it is used first. It never
comes from the `Host` header of a request, so a visitor cannot change the site that your links point
to. If no origin is set, the call throws a `RuntimeError`.

The examples compare the results of `url` and `urlAbsolute`, and build a sitemap and a link in an
email.
