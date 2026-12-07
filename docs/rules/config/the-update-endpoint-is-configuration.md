The update check reads the latest release from the GitHub Releases API of the public repository
(`https://github.com/novis-lang/novis`). The environment variable `NVS_UPDATE_URL` sets another
endpoint. It is not a key in `nvs.toml`: it configures the *tool*, not a deployment, and a serving
process never reads it.

Configurability is what makes the update check testable. The tests run a newer release, the same
release and an unreachable server against a local listener, and CI never touches a real host. The output and its JSON are the tooling chapter's
(`rule:tooling/update-check-states-the-whole-picture`).

- **Memory:** none on the request path. The update check reads one small JSON document per run.

The default is `https://api.github.com/repos/novis-lang/novis/releases/latest`. A variable that is
empty or only whitespace counts as unset. It is read when the command needs it and never kept, and
`nvs --help` lists it.

**Declined:**
- **A Novis-run update endpoint.** GitHub's Releases API already serves the release list of the public
  repository, and a second service is a second thing to secure.
