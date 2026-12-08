The extension id is `novis-lang.nvs`, the publisher half being the GitHub organisation and the name half
the binary's. The publisher is a Marketplace *identifier* — `vsce` holds it to
`/^[a-z0-9][a-z0-9-]*$/i` — so the project's domain `novis-lang.org` cannot be spelled there and is the
`homepage` instead; a dot would in any case leave `publisher.name` with no unambiguous seam.
The language id is `nvs`, and `extensionKind` is `["workspace"]`. The
client spawns `nvs lsp`, which has to be the binary next to the code, so a WSL distro, an SSH host and a
devcontainer all get the remote's toolchain rather than a missing one.

CI produces an installable `.vsix` artifact, and every release attaches it to the GitHub release as
`nvs-<version>.vsix`, at the release's own version (`.github/workflows/release.yml`'s `vsix` job).

**Publishing a release lists that same file on the VS Code Marketplace.** The `novis-lang` publisher
lists it as `novis-lang.nvs`, and the publisher ID was registered as `Novis-Lang`: the Marketplace looks
publishers up without regard to case, as VS Code does extension ids, so the manifest keeps the lowercase
spelling. `release-promote.yml`'s `marketplace` job downloads the release's `.vsix`, checks its build
attestation, and uploads it, so the listing is the bytes `SHA256SUMS` names and nothing is built twice.
It stores no secret: `vsce publish --oidc` exchanges the job's GitHub OIDC token for a Marketplace
token that lasts at most 15 minutes, and the publisher's Trusted Publishing policy accepts it only from
this repository, `release-promote.yml` and the `marketplace` environment. That environment admits `v*`
tags alone and has no reviewer. Publishing the draft is the person's click that lists the extension, and
the `release` environment's approval stood before the tag was cut. The tags-only rule is the gate: the
Marketplace updates every installed copy without the user acting, so the workflow file that publishes is
always one a release tag carries, never one an unattended push to `main` wrote. A repair dispatch runs
on the release's tag, and one on `main` skips the job. A version behind the newest tag is skipped
(`bun nv release --newest`), so publishing an old draft late moves no listing back. `"preview": true`
marks the listing while Novis is before 1.0.

**The same job lists that file on Open VSX**, the registry VSCodium, Cursor and other VS Code builds
read, as `novis-lang.nvs` in the verified `novis-lang` namespace. `ovsx publish --trusted-publishing`
exchanges a second OIDC token for an Open VSX token that lasts five minutes, and the namespace's trusted
publisher accepts it only from the same repository, workflow file and environment. One job holds both
uploads, so the attestation is checked once; `--skip-duplicate` on each
makes a rerun repair whichever upload failed. Open VSX registers a trusted publisher only for an
extension that already has a version, so a new namespace's first version is uploaded by hand with an
access token that is deleted straight after (`docs/release.md` § 7).

The package carries the branding the listing shows. `media/novis-logo.png` is the extension's icon and both languages' file icon, copied from
`website/media/` because a `.vsix` holds no path out of its own directory; `displayName` is the H1 of the
repository's `README.md`, the same home `nvs --help`'s first line reads from
(`rule:packaging/the-banner-states-the-build`), and the extension's own suite asserts it against that
file rather than agreeing with it by hand. `editors/vscode` is a TypeScript package outside the Cargo
workspace.

The `.vsix` carries no binary either, on any platform:
`rule:ide/the-extension-guides-an-install-and-never-bundles-one` is how a machine without `nvs` gets one,
and why a copy the extension installed is tried after the user's own toolchain rather than before it.

**Declined:**
- **A personal access token for the Marketplace.** It is one secret in the repository, valid for up to
  a year across every Azure DevOps organisation of its owner, and it has to be renewed by hand. The
  Trusted Publishing token has none of the three.
- **A Microsoft Entra ID identity signing in through `azure/login`.** It works without a secret too,
  but it is a second account to keep: an Azure resource, a federated credential that must match
  GitHub's immutable subject case for case, and a publisher membership added by a Marketplace profile
  id that only a run signed in as the identity can read. Trusted Publishing is one policy on the
  publisher.
- **An `OVSX_PAT` secret for Open VSX.** It lives until somebody deletes it, and `ovsx` uses a token in
  preference to the trusted publisher, so one left in the repository would silently become the
  credential.
- **A separate Open VSX job.** It would download and verify the same file again.
- **A reviewer on the `marketplace` environment.** Publishing the draft is already the person's
  decision, and the `release` environment's approval came before the tag; a third click on the same
  release adds a wait and no check. The risk it guarded, a listing from a push to `main`, the tags-only
  rule closes. What stays open is a `v*` tag pushed by hand and then published as a release: two
  deliberate steps by someone with write access, who could equally approve a reviewer's request.
