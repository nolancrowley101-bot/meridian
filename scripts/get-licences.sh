#!/bin/bash
# Fetches the licence texts of the firmware in build/hwroot, from the collections it was taken from, in the same versions.
# WHENCE in there lists every file and says whether it may be handed on.
set -euo pipefail
cd "$(dirname "$0")/.."; B=$PWD/build; D=$B/hwroot/lib/apk/db/installed
version() { awk -F: -v p="$1" '/^P:/{f=($2==p)} /^V:/{if(f){sub(/-r[0-9]+$/,"",$2);print $2;exit}}' $D; }
V=$(version linux-firmware-intel); F=$B/firmware-licences/linux-firmware-$V
if [ ! -f $F/WHENCE ]; then
    rm -rf $F $F.git; mkdir -p $F; git clone -q --depth 1 --filter=blob:none --no-checkout --branch $V https://gitlab.com/kernel-firmware/linux-firmware.git $F.git 2>/dev/null
    git -C $F.git sparse-checkout set --no-cone '/LICEN*' '/LICENSES/' '/WHENCE'; git -C $F.git checkout -q; rm -rf $F.git/.git; rmdir $F; mv $F.git $F
fi
V=$(version sof-firmware); F=$B/firmware-licences/sof-firmware-$V
if [ ! -f $F/README.md ]; then mkdir -p $F; for f in LICENCE.Intel LICENCE.NXP Notice.NXP README.md; do curl -fsSL --retry 5 -o $F/$f https://raw.githubusercontent.com/thesofproject/sof-bin/v$V/$f; done; fi
ls -d $B/firmware-licences/*
