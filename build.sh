#!/usr/bin/env bash
# Builds 6Weight and puts a ready-to-copy package in dist/6Weight/.
# Usage: ./build.sh [mods folder]   (with a folder, the package is also copied there)
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release
out=dist/6Weight
rm -rf "$out" && mkdir -p "$out"
cp target/release/libsix_weight.so mod.toml icon.svg README.md stages.example.txt "$out/"
echo "Package: $PWD/$out"
if [ $# -ge 1 ]; then
  mkdir -p "$1/6Weight"
  # Keep a stages.txt the player already made.
  cp "$out"/* "$1/6Weight/"
  echo "Installed to $1/6Weight (enable it in PengVIn Launcher -> Mods)"
fi
