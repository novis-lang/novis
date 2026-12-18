`nvs debug` serves the debug viewer, a page in your browser that shows what your server recorded.

Turn on `[debug] store = true` in `nvs.toml`. Then run `nvs debug open`. It opens the viewer in your
browser and gives the browser your token, a long random text. The viewer opens only in a browser
that has this token. The first page lists the newest requests. Open a request to see its timeline, its queries, its dumps and
its log lines. An exception shows its stack. Other pages show the runs and their tests, the calls
to other servers, the scheduled jobs and queues, and the server's own log lines.

A `file:line` in the viewer opens the file in your editor. Press `?` to see every key.

**Good to know:** `r` sends a recorded request to your server again. The handler runs again, so a
mail is sent again and a row is written again.

**The examples below** show three routes. One makes a dump. One runs the same query once for each
order in a loop. One throws an error that the Errors page counts.
