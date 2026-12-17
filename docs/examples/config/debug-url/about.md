The address that you open the debug viewer at in your browser. There is no default.

Set it when the browser cannot use the address in `[debug] listen`. This happens when `nvs debug`
runs in a container and the container publishes its port as another port. It also happens behind
a proxy. The value is `http://` or `https://`, a host name and an optional port. It has no path, no
query and no `#` part.

`nvs debug` prints its link with this address. The viewer also accepts requests from a page at this
address. Without this setting, the link uses the address in `listen`.

`nvs debug list` reads this setting in the `nvs.toml` of your project folder. It tests the address
and lists the service, also when the service runs in a container. Then the editor can open it.

`nvs debug` reads this setting when it starts. A program cannot change it.
