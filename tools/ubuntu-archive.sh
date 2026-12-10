#!/usr/bin/env bash
# Adds Ubuntu's own package archive to apt's sources on a CI runner that has none, then updates.
#
# The `ubuntu-26.04` runner image 20261207 lists only packages.microsoft.com, so
# `playwright-core install --with-deps` found no font package and failed the `browser` job, while
# the 20261129 image beside it had the archive. A runner that already names
# archive.ubuntu.com, or a mirror of it, is left as it is. Linux runners only.
set -euo pipefail

if grep -rqsE 'archive\.ubuntu\.com|ports\.ubuntu\.com' /etc/apt/sources.list /etc/apt/sources.list.d/; then
    exit 0
fi

codename="$(. /etc/os-release && echo "$VERSION_CODENAME")"
case "$(dpkg --print-architecture)" in
    amd64 | i386) mirror="http://archive.ubuntu.com/ubuntu" ;;
    *) mirror="http://ports.ubuntu.com/ubuntu-ports" ;;
esac
echo "ubuntu-archive: no Ubuntu archive in apt's sources, adding $mirror for $codename" >&2
printf 'Types: deb\nURIs: %s\nSuites: %s %s-updates %s-security\nComponents: main universe\nSigned-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n' \
    "$mirror" "$codename" "$codename" "$codename" | sudo tee /etc/apt/sources.list.d/ubuntu-archive.sources >/dev/null
sudo apt-get update -q
