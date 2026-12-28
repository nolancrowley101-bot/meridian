#!/bin/bash
# Packs OpenClaw, the agent framework, and the Node.js it runs on into one read-only image. Versions are fixed: npm checks
# every package against the checksums in openclaw/package-lock.json, and Alpine's tool checks its packages' signatures.
# Needs npm, squashfs-tools and root (or fakeroot-like rights to change owners). Nothing from npm runs during installation;
# OpenClaw's own setup step runs once afterwards, as an ordinary user without a network.
set -euo pipefail
cd "$(dirname "$0")/.."; HERE=$PWD B=$PWD/build R=$PWD/build/openclaw BIN=$PWD/build/target/x86_64-unknown-linux-musl/release/meridian
KEY=$(cat openclaw/package-lock.json scripts/build-openclaw.sh | sha256sum | cut -c1-16)
[ "$(cat $B/openclaw.key 2>/dev/null)" = "$KEY" ] && [ -f $B/openclaw.img ] && { echo "openclaw.img: up to date"; exit 0; }
echo "building openclaw.img"; rm -rf $R; mkdir -p $R/app $B/npm
$B/apk/apk-tools-static/sbin/apk.static --root $R --initdb --no-scripts --no-cache --arch x86_64 --keys-dir $B/apk/alpine-keys/usr/share/apk/keys/x86_64 -X https://dl-cdn.alpinelinux.org/alpine/v3.25/main add nodejs busybox-binsh > $B/openclaw.log 2>&1 || { tail $B/openclaw.log; exit 1; }
cp openclaw/package.json openclaw/package-lock.json $R/app/
(cd $R/app && npm ci --ignore-scripts --omit=dev --os=linux --cpu=x64 --libc=musl --no-audit --no-fund --cache $B/npm) >> $B/openclaw.log 2>&1 || { tail $B/openclaw.log; exit 1; }
mkdir -p $R/{state,proc,tmp,dev}; chown -R 1000:1000 $R/app $R/state
unshare -mn sh -c "mount -t proc proc $R/proc && mount -t tmpfs tmpfs $R/tmp && mount --bind /dev $R/dev && chmod 1777 $R/tmp && exec chroot --userspec=1000:1000 $R /bin/busybox env -i HOME=/state PATH=/usr/bin:/bin OPENCLAW_STATE_DIR=/state node /app/node_modules/openclaw/scripts/postinstall-bundled-plugins.mjs" >> $B/openclaw.log 2>&1 || { tail $B/openclaw.log; exit 1; }
# left out: its web page (Meridian has the Agents app), type descriptions, and parts for other systems
O=$R/app/node_modules/openclaw; rm -rf $O/dist/control-ui $O/docs $R/app/node_modules/@types $R/app/node_modules/.bin
find $R/app/node_modules -type f \( -name '*.d.ts' -o -name '*.d.mts' -o -name '*.d.cts' -o -name '*.map' \) -delete
find $R/app/node_modules -type d \( -name 'darwin-*' -o -name 'win32-*' -o -name 'linux-arm64' \) -prune -exec rm -rf {} +
# Codex itself, which its plugin runs, is in the developer tools' image. Meridian puts it at /opt/ai when it is used
X=$R/app/node_modules/@openai/codex-linux-x64; rm -rf $X; ln -s /opt/ai/node_modules/@openai/codex-linux-x64 $X
# OpenClaw's own plugin for Codex, checked by npm above, goes with the plugins that OpenClaw comes with
mv $R/app/node_modules/@openclaw/codex $O/dist/extensions/codex
rm -rf $R/etc $R/var $R/lib/apk $R/state $R/usr/share/{man,doc} $R/sbin; mkdir -p $R/state
mkdir -p $R/licenses; cp $O/LICENSE $R/licenses/openclaw; cp $O/THIRD_PARTY_NOTICES.md $R/licenses/openclaw-parts.md; L=$B/dl/node-LICENSE; N=1566d3e45ef9276ddbf693d9eb7e4fa60d25261c13f9feebb800158294d88cc8
echo "$N  $L" | sha256sum -c --status 2>/dev/null || curl -fsS -o $L https://raw.githubusercontent.com/nodejs/node/v26.15.1/LICENSE; echo "$N  $L" | sha256sum -c --status; cp $L $R/licenses/node
chown -R 0:0 $R; chmod -R u=rwX,go=rX $R/app; chmod 711 $R/usr/bin/node # not readable, so its memory, with the user's key, is closed to their other programs
# Start it once and let it try one task without a model, so that the image can carry its compiled code: starting is faster
W=$(mktemp -d $B/warm.XXXX); T=$(mktemp -d /usr/local/lib/meridian-build.XXXX); trap 'rm -rf "$W" "$T"' EXIT; chmod 755 $T; install -m755 $BIN $T/meridian; mkdir -p $W/{home/.config,run,agents}; printf 'agent.provider = local\nagent.local.url = http://127.0.0.1:9/v1\nagent.local.model = none\n' > $W/home/.config/meridian.conf; chown -R 1000:1000 $W
E="env -i HOME=$W/home XDG_RUNTIME_DIR=$W/run MERIDIAN_AGENTS=$W/agents MERIDIAN_OPENCLAW=$R PATH=/usr/bin:/bin"; U="setpriv --reuid 1000 --regid 1000 --clear-groups $E $T/meridian"
(cd /; sleep 100 | $U agentd > $W/log 2>&1 & echo $! > $W/pid; for i in $(seq 50); do [ -S $W/run/agents.sock ] && break; sleep 0.1; done; timeout 90 $U agent --no-files hello >> $W/log 2>&1 || true; kill $(cat $W/pid); for i in $(seq 100); do kill -0 $(cat $W/pid) 2>/dev/null || break; sleep 0.1; done)
C=$W/agents/openclaw/.cache; [ -d $C ] && [ "$(find $C -type f | wc -l)" -gt 500 ] || { echo "OpenClaw did not start:"; tail -5 $W/log | cut -c1-400; exit 1; }
cp -r $C $R/app/cache; chown -R 0:0 $R/app/cache; chmod -R u=rwX,go=rX $R/app/cache
mksquashfs $R $B/openclaw.img.new -noappend -comp zstd -Xcompression-level 15 -b 256K -no-progress >> $B/openclaw.log 2>&1; mv $B/openclaw.img.new $B/openclaw.img; echo $KEY > $B/openclaw.key
echo "openclaw.img: $(du -h $B/openclaw.img | cut -f1) compressed, $(du -sh $R | cut -f1) unpacked"
