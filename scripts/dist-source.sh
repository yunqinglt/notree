#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
tree=$(git rev-parse --verify "${1:-HEAD}^{tree}")
version=$(git show "$tree:Cargo.toml" | sed -n 's/^version = "\([^"]*\)"$/\1/p')
name="notree-${version:?Missing workspace version}"
mkdir -p target/arch
git -c tar.umask=0022 archive --format=tar --prefix="$name/" --mtime=2000-01-01T00:00:00Z \
    "$tree" -- Cargo.lock Cargo.toml LICENSE README.md crates data docs scripts |
    gzip -n > "target/arch/$name.tar.gz"
sha256sum "target/arch/$name.tar.gz"
