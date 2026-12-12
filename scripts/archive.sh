#!/bin/sh
# Run on a native Linux or macOS release runner from the repository root.
set -eu
name=cloudflare-r2-exporter
case $(uname -s) in
  Linux) os=linux ;;
  Darwin) os=macos ;;
  *) exit 1 ;;
esac
case $(uname -m) in
  x86_64) arch=amd64 ;;
  aarch64|arm64) arch=arm64 ;;
  *) exit 1 ;;
esac
cargo build --locked --release
version=$(target/release/$name --version | cut -d' ' -f2)
mkdir -p dist
COPYFILE_DISABLE=1 tar -czf "dist/$name-v$version-$os-$arch.tar.gz" LICENSE README.md -C target/release "$name"
