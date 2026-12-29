#!/bin/bash
# Builds the complete OS from source. Pass --fast to rebuild only the userspace and the disc image.
set -euo pipefail
cd "$(dirname "$0")"
if [ "${1:-}" != --fast ]; then scripts/fetch.sh; scripts/build-kernel.sh; scripts/build-base.sh; fi
cargo build --release
scripts/build-rootfs.sh
scripts/build-hardware.sh
scripts/build-voice.sh
scripts/build-openclaw.sh
scripts/build-devtools.sh
scripts/build-iso.sh
