- **A test server that shares the client's protocol code cannot catch a bug both sides make.** In
  `file-transfer` stages 5 to 7, every `nvs-ssh` test passed against the crate's own `test-server`,
  and the first run against a real OpenSSH `sshd` in stage 8 failed every connection: ChaCha20
  packets counted the length field in their alignment on both sides. For a wire protocol, run one
  case against a real peer early, as `crates/nvs-cli/tests/file_transfer_interop.rs` does in inetd
  mode, not only in the interop stage. See `crates/nvs-ssh/src/cipher.rs`.
