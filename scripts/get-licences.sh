#!/bin/bash
# Fetches the licence texts of the firmware in build/hwroot, from the collections it was taken from, in the same versions.
# WHENCE in there lists every file and says whether it may be handed on. With "all", also those of Codex, and the text of every
# licence that a package of Alpine Linux names, from the SPDX list; these are for the disc and the release.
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
[ "${1:-}" = all ] || { ls -d $B/firmware-licences/*; exit; }
V=$(sed -n 's/.*"@openai\/codex": "\(.*\)".*/\1/p' devtools/package.json); F=$B/other-licences/codex-$V
if [ ! -f $F/NOTICE ]; then mkdir -p $F; for f in LICENSE NOTICE; do curl -fsSL --retry 5 -o $F/$f https://raw.githubusercontent.com/openai/codex/rust-v$V/$f; done; fi
# names that are not on the list (such as "custom" or "Public Domain") are skipped; SOURCES.md leads to the source with its own text
F=$B/other-licences/spdx; mkdir -p $F
(echo Classpath-exception-2.0; sed -n 's/^L://p' $B/hwroot/lib/apk/db/installed $B/devtools/lib/apk/db/installed) | grep -oE '[A-Za-z0-9.+-]+' | sort -u | grep -vxE 'AND|OR|WITH|Public|Domain|Public-Domain|custom' | while read -r n; do [ -f $F/$n.txt ] || [ -f $F/$n.none ] || echo $n; done | xargs -r -P 8 -I{} bash -c '
    c=$(curl -sSL --retry 5 -o "$1/{}.part" -w "%{http_code}" "https://raw.githubusercontent.com/spdx/license-list-data/v3.27.0/text/{}.txt"); if [ $c = 200 ]; then mv "$1/{}.part" "$1/{}.txt"; elif [ $c = 404 ]; then rm "$1/{}.part"; touch "$1/{}.none"; else echo "{}: $c" >&2; exit 1; fi' _ $F
echo "licence texts: $(ls $F | grep -c txt), not on the list: $(cd $F; ls | sed -n 's/\.none$//p' | tr '\n' ' ')"
