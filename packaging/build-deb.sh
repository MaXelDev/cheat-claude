#!/usr/bin/env bash
# Builds the .deb inside an Ubuntu 24.04 container (links against Ubuntu's libraries).
# Usage: packaging/build-deb.sh   → dist/cheat-claude_<version>_amd64.deb
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p dist
podman run --rm -v "$PWD:/src:ro,Z" -v "$PWD/dist:/dist:Z" docker.io/library/ubuntu:24.04 bash -euc '
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq curl build-essential pkg-config libgtk-4-dev libadwaita-1-dev dpkg-dev >/dev/null
    curl -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal >/dev/null
    . "$HOME/.cargo/env"
    cargo install -q cargo-deb
    mkdir /build && cd /build && tar -C /src --exclude=./target --exclude=./dist --exclude=./.git -cf - . | tar -xf -
    cargo deb -q -o /dist/
'
ls -l dist/*.deb
