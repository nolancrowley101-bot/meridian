#!/bin/bash
# Makes voice.img: whisper.cpp and one speech model. Speech is turned into text on this computer, in a closed room without a
# network. The folder becomes the root of that room. Needs root.
set -euo pipefail
cd "$(dirname "$0")/.."; B=$PWD/build R=$PWD/build/voice A=https://dl-cdn.alpinelinux.org/alpine/v3.25; L=$B/voice.log
M=ggml-base-q5_1.bin SUM=422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898
KEY=$(cat scripts/build-voice.sh voice/voice.c | sha256sum | cut -c1-16); [ "$(cat $B/voice.key 2>/dev/null)" = "$KEY" ] && [ -f $B/voice.img ] && { echo "voice.img: up to date"; exit 0; }
[ -f $B/dl/$M ] || { curl -fsSL --retry 5 -o $B/dl/$M.new https://huggingface.co/ggerganov/whisper.cpp/resolve/main/$M; mv $B/dl/$M.new $B/dl/$M; }
echo "$SUM  $B/dl/$M" | sha256sum -c --quiet
rm -rf $R $R.all; mkdir -p $R.all $B/apkcache; : > $L; trap 'tail -5 $L' ERR
apk() { $B/apk/apk-tools-static/sbin/apk.static --root $R.all --arch x86_64 --keys-dir $B/apk/alpine-keys/usr/share/apk/keys/x86_64 -X $A/main -X $A/community --cache-dir $B/apkcache --no-progress "$@"; }
export -f apk; export R B A; unshare -m bash -c 'mkdir -p $R.all/dev $R.all/proc $R.all/tmp; mount -t proc proc $R.all/proc; mount --bind /dev $R.all/dev; apk add --initdb busybox gcc musl-dev libggml-dev whisper.cpp-dev whisper.cpp-libs; cp voice/voice.c $R.all/tmp/; chroot $R.all /usr/bin/gcc -O2 -Wall -o /usr/bin/voice /tmp/voice.c -lwhisper -lggml -lggml-base' >> $L 2>&1
# only the program, and the libraries it opens
mkdir -p $R/{usr/bin,usr/lib,lib,proc,dev,tmp,share}; cp $R.all/usr/bin/voice $R/usr/bin/; cp -a $R.all/lib/ld-musl-x86_64.so.1 $R/lib/
need() { readelf -d "$1" | sed -n 's/.*NEEDED.*\[\(.*\)\]/\1/p'; }
add() { local n; for n in $(need "$1"); do if [ -e $R/usr/lib/$n ] || [ -e $R/lib/$n ]; then continue; fi; local f; f=$(ls $R.all/usr/lib/$n $R.all/lib/$n 2>/dev/null | head -1 || true); [ -n "$f" ] || { echo "missing $n" >> $L; continue; }; cp -L $f $R/usr/lib/$n; add $f; done; return 0; }
add $R/usr/bin/voice; for d in $(cd $R.all; find usr/lib usr/libexec -name 'libggml-cpu*.so' 2>/dev/null); do mkdir -p $R/$(dirname $d); cp $R.all/$d $R/$d; add $R.all/$d; done
cp $B/dl/$M $R/share/model.bin; mkdir -p $R/usr/share/licenses; echo "whisper.cpp and ggml: MIT License, Copyright (c) 2023-2026 The ggml authors. Speech model: OpenAI Whisper base, MIT License, Copyright (c) 2022 OpenAI." > $R/usr/share/licenses/voice
mksquashfs $R $B/voice.img.new -noappend -comp zstd -Xcompression-level ${LEVEL:-19} -b 1M -all-root -no-progress >> $L 2>&1; mv $B/voice.img.new $B/voice.img; rm -rf $R.all; echo $KEY > $B/voice.key
echo "voice.img: $(du -h $B/voice.img | cut -f1) compressed, $(du -sh $R | cut -f1) unpacked"
