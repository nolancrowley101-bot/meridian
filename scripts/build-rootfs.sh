#!/bin/bash
# Assembles the whole operating system into one compressed image that the kernel unpacks into memory at boot.
set -euo pipefail
cd "$(dirname "$0")/.."
B=build R=build/root BIN=build/target/x86_64-unknown-linux-musl/release
# Alpine's static package tool, trusted keys and CA list, for the optional /linux tree. Fetched over HTTPS from Alpine's current release.
A=https://dl-cdn.alpinelinux.org/alpine/v3.25/main/x86_64
mkdir -p $B/dl $B/apk
get() { local n; n=$(ls $B/dl | grep -E "^$1-[0-9].*\.apk$" | tail -1 || true)
    if [ -z "$n" ]; then n=$(curl -fsS $A/ | grep -oE "\"$1-[0-9][^\"]*\.apk\"" | tr -d '"' | tail -1); curl -fsS -o "$B/dl/$n" "$A/$n"; fi
    mkdir -p $B/apk/$1; tar -xzf "$B/dl/$n" -C $B/apk/$1 2>/dev/null; echo "  $n"; }
for p in apk-tools-static alpine-keys ca-certificates-bundle; do get $p; done
rm -rf $R; mkdir -p $R/{bin,sbin,usr/{bin,sbin,libexec,share/pkg},etc/{ssl/certs,meridian,skel},proc,sys,dev,run,tmp,root,home,data,linux,lib}
chmod 1777 $R/tmp; chmod 700 $R/root
cp build/busybox $R/bin/; build/busybox --list | while read -r a; do case $a in busybox|init|linuxrc|sudo) ;; *) ln -s busybox $R/bin/$a;; esac; done
cp build/mke2fs build/e2fsck $R/sbin/
cp $BIN/meridian $R/usr/bin/; cp $BIN/sudo $R/usr/bin/; ln -s ../usr/bin/meridian $R/sbin/init; ln -s usr/bin/meridian $R/init; ln -s meridian $R/usr/bin/linux-run; ln -s meridian $R/usr/bin/modprobe; ln -s meridian $R/usr/bin/agent; ln -s meridian $R/usr/bin/openclaw
ln -s ../../bin/busybox $R/usr/bin/env
# programs compiled here, or installed with pip or npm, look for the shared libraries of the developer tools
mkdir -p $R/lib64; for l in ld-musl-x86_64.so.1 libgcompat.so.0; do ln -s /linux/lib/$l $R/lib/$l; done; ln -s /linux/lib/ld-linux-x86-64.so.2 $R/lib64/; printf '/linux/lib\n/linux/usr/local/lib\n/linux/usr/lib\n' > $R/etc/ld-musl-x86_64.path
cp rootfs/usr/bin/* $R/usr/bin/; cp rootfs/etc/* $R/etc/
cp $B/apk/apk-tools-static/sbin/apk.static $R/usr/libexec/apk
cp -rL $B/apk/alpine-keys/usr/share/apk/keys/x86_64 $R/usr/share/pkg/keys
cp $B/apk/ca-certificates-bundle/etc/ssl/certs/ca-certificates.crt $R/etc/ssl/certs/; ln -s certs/ca-certificates.crt $R/etc/ssl/cert.pem
printf 'root:x:0:0:root:/root:/bin/sh\nuser:x:1000:1000:User:/home/user:/bin/sh\nnobody:x:65534:65534:nobody:/:/bin/false\n' > $R/etc/passwd
printf 'root:x:0:\ntty:x:5:\nuser:x:1000:\nnobody:x:65534:\n' > $R/etc/group
printf '127.0.0.1 localhost meridian\n::1 localhost\n' > $R/etc/hosts; : > $R/etc/resolv.conf
printf 'NAME="Meridian"\nID=meridian\nVERSION_ID="%s"\nPRETTY_NAME="Meridian %s"\n' "$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)" "$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)" > $R/etc/os-release
mkdir -p $R/etc/skel/{Documents,Downloads,Pictures,Projects}
cp rootfs/welcome.md "$R/etc/skel/Documents/Getting started.md"
mkdir -p $R/usr/share/licenses; cp assets/fonts/*LICENSE* assets/fonts/*OFL* $R/usr/share/licenses/ 2>/dev/null || true
chmod 755 $R/usr/bin/* $R/etc/udhcpc.script $R/usr/libexec/apk $R/sbin/*; chmod 4755 $R/usr/bin/sudo; chmod 644 $R/etc/profile
# /dev/console and /dev/null exist before devtmpfs is mounted, so early messages have somewhere to go
mknod -m 600 $R/dev/console c 5 1 2>/dev/null || true; mknod -m 666 $R/dev/null c 1 3 2>/dev/null || true
(cd $R && find . -print0 | sort -z | cpio --null -o -H newc -R 0:0 --quiet) | zstd -q -15 -T0 -f -o $B/system.img
echo "system.img: $(du -h $B/system.img | cut -f1) compressed, $(du -sh $R | cut -f1) unpacked"
