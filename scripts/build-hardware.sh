#!/bin/bash
# Makes the two images for real computers: drivers.img, the kernel's modules (they fit exactly one kernel), and hardware.img,
# firmware plus a small Alpine Linux tree with the services Meridian does not write itself: Wi-Fi keys (wpa_supplicant),
# Bluetooth (BlueZ), sound (PipeWire), disk tools. They run inside that tree, not in the system. Needs root.
set -euo pipefail
cd "$(dirname "$0")/.."; B=$PWD/build; A=https://dl-cdn.alpinelinux.org/alpine/v3.25; L=$B/hardware.log
V=$(ls $B/modules/lib/modules)
if [ "$(cat $B/drivers.key 2>/dev/null)" != "$(stat -c %Y $B/modules/lib/modules/$V/modules.dep) $V" ] || [ ! -f $B/drivers.img ]; then
    rm -rf $B/drv; mkdir -p $B/drv; cp -a $B/modules/lib/modules/$V $B/drv/; rm -f $B/drv/$V/{modules.symbols*,modules.devname,modules.softdep.bin}
    mksquashfs $B/drv $B/drivers.img.new -noappend -comp zstd -Xcompression-level ${LEVEL:-19} -b 1M -all-root -no-progress > $B/drivers.log 2>&1; mv $B/drivers.img.new $B/drivers.img; echo "$(stat -c %Y $B/modules/lib/modules/$V/modules.dep) $V" > $B/drivers.key
fi
echo "drivers.img: $(du -h $B/drivers.img | cut -f1) compressed, $(du -sh $B/modules | cut -f1) unpacked"
KEY=$(cat scripts/build-hardware.sh hardware/* | sha256sum | cut -c1-16)
[ "$(cat $B/hardware.key 2>/dev/null)" = "$KEY" ] && [ -f $B/hardware.img ] && { echo "hardware.img: up to date"; exit 0; }
scripts/get-apk.sh
R=$B/hwroot; rm -rf $R; mkdir -p $R $B/apkcache; : > $L; trap 'tail -5 $L' ERR
P=$(grep -v '^#' hardware/packages | tr '\n' ' ')
apk() { $B/apk/apk-tools-static/sbin/apk.static --root $R --arch x86_64 --keys-dir $B/apk/alpine-keys/usr/share/apk/keys/x86_64 -X $A/main -X $A/community --cache-dir $B/apkcache --no-progress "$@"; }
export -f apk; export R B A P; unshare -m bash -c 'mkdir -p $R/dev $R/proc $R/tmp; mount -t proc proc $R/proc; mount --bind /dev $R/dev; apk add --initdb $P' >> $L 2>&1
# only the firmware that a driver in drivers.img can ask for. Some makers' drivers build the names while they run
scripts/get-licences.sh >> $L; W=$(ls -d $B/firmware-licences/linux-firmware-$(grep -A3 '^P:linux-firmware-intel$' $R/lib/apk/db/installed | sed -n 's/^V:\(.*\)-r.*/\1/p'))
python3 -I hardware/firmware.py $B/modules/lib/modules/$V $R/lib/firmware $W/WHENCE >> $L
cp hardware/*.conf $R/etc/ 2>/dev/null || true; mkdir -p $R/etc/wireplumber/wireplumber.conf.d $R/etc/pipewire/pipewire.conf.d; mv $R/etc/60-*.conf $R/etc/wireplumber/wireplumber.conf.d/ 2>/dev/null || true
rm -rf $R/usr/share/{doc,man,info,locale,gtk-doc,bash-completion,zsh} $R/var/cache/apk/* $R/boot $R/media $R/dev/* $R/usr/lib/*.a $R/usr/include $R/home $R/root $R/srv $R/opt; mkdir -p $R/{proc,sys,dev,run,tmp,home,data,var/lib/bluetooth,var/run}
mkdir -p $R/usr/share/licenses; cp -r $B/firmware-licences/* $R/usr/share/licenses/
grep -q '^user:' $R/etc/passwd || { echo 'user:x:1000:1000:User:/home/user:/bin/sh' >> $R/etc/passwd; echo 'user:x:1000:' >> $R/etc/group; }
mksquashfs $R $B/hardware.img.new -noappend -comp zstd -Xcompression-level ${LEVEL:-19} -b 1M -no-progress >> $L 2>&1; mv $B/hardware.img.new $B/hardware.img; echo $KEY > $B/hardware.key
echo "hardware.img: $(du -h $B/hardware.img | cut -f1) compressed, $(du -sh $R | cut -f1) unpacked"
