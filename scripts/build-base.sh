#!/bin/sh -e
# BusyBox (command-line tools) and e2fsprogs (mkfs.ext4), compiled statically against musl. The two run in parallel.
cd "$(dirname "$0")/.."; R=$PWD; K=$R/build/src/linux-6.18.71
[ -d build/khdr/include ] || make -C $K -s headers_install INSTALL_HDR_PATH=$R/build/khdr
busybox() {
  [ -d build/src/busybox-1.37.0 ] || tar -C build/src -xf build/dl/busybox-1.37.0.tar.bz2
  cd build/src/busybox-1.37.0
  make -s defconfig >/dev/null
  sed -i 's/^# CONFIG_STATIC is not set/CONFIG_STATIC=y/; s/^CONFIG_TC=y/# CONFIG_TC is not set/; s|^CONFIG_EXTRA_CFLAGS=.*|CONFIG_EXTRA_CFLAGS="-I'$R'/build/khdr/include"|; s/^CONFIG_SHA1_HWACCEL=y/# CONFIG_SHA1_HWACCEL is not set/; s/^CONFIG_SHA256_HWACCEL=y/# CONFIG_SHA256_HWACCEL is not set/' .config
  yes '' | make -s oldconfig >/dev/null
  make -s -j2 CC=musl-gcc busybox
  cp busybox $R/build/busybox
}
e2fs() {
  [ -d build/src/e2fsprogs-1.47.4 ] || tar -C build/src -xf build/dl/e2fsprogs-1.47.4.tar.xz
  cd build/src/e2fsprogs-1.47.4
  [ -f Makefile ] || CC=musl-gcc CFLAGS="-Os -I$R/build/khdr/include" LDFLAGS=-static ./configure -q --disable-nls --disable-uuidd --disable-fuse2fs --disable-debugfs --disable-imager --disable-resizer --disable-defrag --enable-libuuid --enable-libblkid
  make -s -j2 libs; make -s -C misc mke2fs; make -s -C e2fsck e2fsck
  strip -o $R/build/mke2fs misc/mke2fs; strip -o $R/build/e2fsck e2fsck/e2fsck
}
(busybox) > build/busybox.log 2>&1 & a=$!
(e2fs) > build/e2fs.log 2>&1 & b=$!
r=0; wait $a || { echo "busybox failed"; tail -5 build/busybox.log; r=1; }
wait $b || { echo "e2fsprogs failed"; tail -5 build/e2fs.log; r=1; }
ls -la build/busybox build/mke2fs build/e2fsck; exit $r
