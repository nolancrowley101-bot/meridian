#!/bin/bash
# Packs the developer tools into one read-only image: a small Alpine Linux tree with the packages in devtools/packages, plus
# Codex exactly as its maker publishes it. It becomes the bottom layer of /linux, so `pkg` can add to it. Claude Code belongs to
# Anthropic and may not be handed on, so it stays out of the image: every computer fetches it from its maker (src/update.rs).
# The tree in build/devtools keeps it, for the tests.
# Alpine's tool checks the signature of every package, npm checks the checksums in devtools/package-lock.json. Needs root.
set -euo pipefail
cd "$(dirname "$0")/.."; B=$PWD/build R=$PWD/build/devtools D=$PWD/devtools A=https://dl-cdn.alpinelinux.org/alpine/v3.25
KEY=$(cat devtools/package-lock.json devtools/packages scripts/build-devtools.sh | sha256sum | cut -c1-16)
[ "$(cat $B/devtools.key 2>/dev/null)" = "$KEY" ] && [ -f $B/devtools.img ] && { echo "devtools.img: up to date"; exit 0; }
echo "building devtools.img"; rm -rf $R; mkdir -p $R $B/apkcache $B/npm; L=$B/devtools.log; : > $L; trap 'tail -5 $L' ERR
P=$(grep -v '^#' devtools/packages | tr '\n' ' ')
apk() { $B/apk/apk-tools-static/sbin/apk.static --root $R --arch x86_64 --keys-dir $B/apk/alpine-keys/usr/share/apk/keys/x86_64 -X $A/main -X $A/community --cache-dir $B/apkcache --no-progress "$@"; }
# the packages' own setup steps run inside the new tree and see nothing of this computer's files
export -f apk; export R B A P; unshare -m bash -c 'mkdir -p $R/dev $R/proc $R/tmp; mount -t proc proc $R/proc; mount --bind /dev $R/dev; apk add --initdb $P' >> $L 2>&1
mkdir -p $R/opt/ai; cp devtools/package.json devtools/package-lock.json $R/opt/ai/; (cd $R/opt/ai && npm ci --ignore-scripts --os=linux --cpu=x64 --libc=musl --no-audit --no-fund --cache $B/npm) >> $L 2>&1
C=node_modules/@openai/codex-linux-x64/vendor/x86_64-unknown-linux-musl; rm -rf $R/opt/ai/$C/codex-resources/voice $R/opt/ai/node_modules/.bin # talking to it needs sound, which Meridian does not have
rm -rf $R/opt/ai/node_modules/@anthropic-ai/claude-code-linux-x64 # the same program for another C library
mkdir $R/opt/ai/bin; ln -s ../node_modules/@anthropic-ai/claude-code-linux-x64-musl/claude $R/opt/ai/bin/claude; ln -s ../$C/bin/codex $R/opt/ai/bin/codex # what agents use
ln -s /opt/ai/node_modules/@anthropic-ai/claude-code-linux-x64-musl/claude $R/usr/bin/claude; ln -s /opt/ai/node_modules/@openai/codex/bin/codex.js $R/usr/bin/codex
# an update gets the AI tools straight from their makers; this name says whether that is needed (see src/update.rs)
python3 -I scripts/ai-tools.py --id > $R/opt/ai/id
# the tunnel for the agents' website, in a folder of its own that becomes the root of the room it runs in
mkdir -p $R/opt/cloudflared/bin $R/usr/share/licenses/cloudflared; install -m755 $B/dl/cloudflared-linux-amd64 $R/opt/cloudflared/bin/cloudflared; cp $B/dl/LICENSE $R/usr/share/licenses/cloudflared/LICENSE
# what `pkg` sets up in an empty tree
printf '%s\n' "$A/main" "$A/community" > $R/etc/apk/repositories; mkdir -p $R/{proc,sys,dev,run,tmp,home,var/cache/apk}; : > $R/etc/resolv.conf; : > $R/etc/machine-id
grep -q '^user:' $R/etc/passwd || { echo 'user:x:1000:1000:User:/home/user:/bin/bash' >> $R/etc/passwd; echo 'user:x:1000:' >> $R/etc/group; }
printf '#!/bin/sh\nexec firefox-esr "$@"\n' > $R/usr/bin/firefox; printf '#!/bin/sh\nexec firefox-esr "$@"\n' > $R/usr/bin/x-www-browser; chmod 755 $R/usr/bin/{firefox,x-www-browser}
mkdir -p $R/usr/lib/firefox-esr/distribution; echo '{"policies":{"DisableTelemetry":true,"DontCheckDefaultBrowser":true,"OverrideFirstRunPage":"","OverridePostUpdatePage":""}}' > $R/usr/lib/firefox-esr/distribution/policies.json
cat > $R/etc/profile.d/zz-meridian.sh <<'END'
# Developer Shell
export PATH="$HOME/.local/bin:$PATH" PAGER=less
if [ -n "$BASH_VERSION" ]; then PS1='\[\e[1;34m\]\w\[\e[0m\] \$ '; alias ls='ls --color=auto' ll='ls -lah' grep='grep --color=auto'; [ -r "$HOME/.bashrc" ] && . "$HOME/.bashrc"; fi
END
# a wrapper for each command Meridian does not have itself, as `pkg` makes them
mkdir -p $R/.commands; for f in $R/usr/local/bin/* $R/usr/bin/* $R/bin/*; do n=${f##*/}; [ "$n" = "*" ] && continue; [ -e build/root/bin/$n ] || [ -L build/root/bin/$n ] || [ -e build/root/usr/bin/$n ] || [ -L build/root/usr/bin/$n ] || [ -e build/root/sbin/$n ] || [ -L build/root/sbin/$n ] || ln -sf /usr/bin/meridian $R/.commands/$n; done
rm -rf $R/usr/share/{doc,gtk-doc,info,icons/HighContrast} $R/var/cache/apk/* $R/boot $R/media $R/dev/*; find $R/usr/share/applications -name '*.desktop' ! -name '*firefox*' -delete
find $R/usr/lib/python3* -depth -type d \( -name test -o -name tests -o -name idlelib \) -path '*python3.[0-9]*/*' -maxdepth 2 -exec rm -rf {} +
# parts only needed to build static copies of Python, GCC and Java themselves
rm -rf $R/usr/lib/python3*/config-*/libpython*.a $R/usr/bin/lto-dump $R/usr/lib/jvm/*/jmods $R/usr/share/cmake/Help
rm -f $R/usr/lib/python3*/EXTERNALLY-MANAGED # Python's own library is read-only here, so `pip install` goes to the user's folder
mksquashfs $R $B/devtools.img.new -noappend -comp zstd -Xcompression-level ${LEVEL:-19} -b 1M -no-progress -wildcards -e 'opt/ai/node_modules/@anthropic-ai/*' opt/ai/id >> $L 2>&1
if unsquashfs -l $B/devtools.img.new | grep -E '@anthropic-ai/.|claude-code'; then echo "Claude Code is in the image; stopping." >&2; rm $B/devtools.img.new; exit 1; fi
mv $B/devtools.img.new $B/devtools.img; echo $KEY > $B/devtools.key
echo "devtools.img: $(du -h $B/devtools.img | cut -f1) compressed, $(du -sh $R | cut -f1) unpacked"
