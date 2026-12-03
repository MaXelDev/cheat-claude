#!/usr/bin/env bash
# Cross-compiles the Windows .exe inside a container (MinGW), nothing to install on the host.
# Usage: packaging/build-windows.sh   → dist/cheat-claude.exe
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p dist
podman run --rm -v "$PWD:/src:ro,Z" -v "$PWD/dist:/dist:Z" docker.io/library/debian:trixie bash -euc '
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq curl gcc libc6-dev gcc-mingw-w64-x86-64 >/dev/null
    curl -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal -t x86_64-pc-windows-gnu >/dev/null
    . "$HOME/.cargo/env"
    mkdir /build && cd /build && tar -C /src --exclude=./target --exclude=./dist --exclude=./.git -cf - . | tar -xf -
    cargo build -q --release --target x86_64-pc-windows-gnu
    cp target/x86_64-pc-windows-gnu/release/cheat-claude.exe /dist/
'
ls -l dist/cheat-claude.exe
