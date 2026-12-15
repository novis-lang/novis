- **A client that half-closes right after its request reads no answer from the server.** In
  `wire-followups`' stage 4, the `hyper_head` fuzz check wrote a plain `GET`, called
  `shutdown(Write)` and read nothing back, because `hyper`'s `half_close` is off and it drops an
  answer still being made at end of stream. Only a pipelined pair got a `200`. Leave the connection
  open and let the server's waits end it, as `read_back` in `serve.rs` does. See
  `crates/nvs-fuzz-checks/src/hyper_head.rs`.
