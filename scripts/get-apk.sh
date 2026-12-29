#!/bin/bash
# Fetches Alpine's package tool, its keys and the list of trusted certificates, unless they are here already.
set -euo pipefail
cd "$(dirname "$0")/.."; B=build
# Alpine's static package tool, trusted keys and CA list, for the optional /linux tree. Fetched over HTTPS from Alpine's current release.
A=https://dl-cdn.alpinelinux.org/alpine/v3.25/main/x86_64
mkdir -p $B/dl $B/apk
get() { local n; n=$(ls $B/dl | grep -E "^$1-[0-9].*\.apk$" | tail -1 || true)
    if [ -z "$n" ]; then n=$(curl -fsS $A/ | grep -oE "\"$1-[0-9][^\"]*\.apk\"" | tr -d '"' | tail -1); curl -fsS -o "$B/dl/$n" "$A/$n"; fi
    mkdir -p $B/apk/$1; tar -xzf "$B/dl/$n" -C $B/apk/$1 2>/dev/null; echo "  $n"; }
for p in apk-tools-static alpine-keys ca-certificates-bundle; do get $p; done
