The address that `nvs debug` serves the debug viewer on. It is an IP address and a port. The default
is `127.0.0.1:8137`.

`nvs debug` prints this address when it starts. Run `nvs debug open` to open the viewer in your
browser. `nvs debug --listen <address>` uses another address for one run. If the port is in use,
`nvs debug` stops with an error. When another `nvs debug` uses the port, the error names its project.

On every address, the viewer needs the token. On a loopback address, such as `127.0.0.1`, the
viewer uses plain HTTP. A loopback address is one that only the same computer can reach. On any
other address, the viewer uses HTTPS. `nvs debug` creates a certificate and a key in `debug/` in
the data folder. Then it prints a link that contains the token. Open that link once. The browser
keeps the token in a cookie until you close the browser.

`[debug] tls_cert_file`, `tls_key_file` and `token_file` name your own files instead. `nvs debug`
reads this setting when it starts. A program cannot change it.
