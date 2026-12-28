#!/bin/bash
# Downloads the source archives the build needs, and refuses any that do not match the checksum recorded here.
set -euo pipefail
cd "$(dirname "$0")/.."; mkdir -p build/dl build/src
get() {
    local f=build/dl/${2##*/}
    if ! echo "$1  $f" | sha256sum -c --status 2>/dev/null; then
        echo "downloading ${2##*/}"; curl -fSL --retry 3 -sS -o "$f.part" "$2"
        echo "$1  $f.part" | sha256sum -c --status || { echo "${2##*/} does not match its checksum; stopping." >&2; exit 1; }
        mv "$f.part" "$f"
    fi
}
get d11c81147c62c5e79497a5b21c53e157cc76ffca768b677f52d8433664896536 https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-6.18.71.tar.xz
get 3311dff32e746499f4df0d5df04d7eb396382d7e108bb9250e7b519b837043a4 https://busybox.net/downloads/busybox-1.37.0.tar.bz2
get fd5bf388cbdbe006a3d3b318d983b2948382440acc85a87f1e7d108653e8db0b https://cdn.kernel.org/pub/linux/kernel/people/tytso/e2fsprogs/v1.47.4/e2fsprogs-1.47.4.tar.xz
# opens the agents' website to the internet when the user wants that. Cloudflare's package server has the same file
get 758796d8fdea3c095a6899865e50a7a80b99d12d63a6e0e881ac14dcb1da51c2 https://github.com/cloudflare/cloudflared/releases/download/2026.12.2/cloudflared-linux-amd64
get 58d1e17ffe5109a7ae296caafcadfdbe6a7d176f0bc4ab01e12a689b0499d8bd https://raw.githubusercontent.com/cloudflare/cloudflared/2026.12.2/LICENSE
