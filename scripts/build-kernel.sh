#!/bin/sh -e
# Builds the kernel from kernel.org source with Meridian's own configuration.
cd "$(dirname "$0")/.."; V=6.18.71; S=build/src/linux-$V
[ -d $S ] || tar -C build/src -xf build/dl/linux-$V.tar.xz
make -C $S -s x86_64_defconfig
(cd $S && ./scripts/kconfig/merge_config.sh -m .config "$OLDPWD/kernel/meridian.config" >/dev/null 2>&1)
make -C $S -s olddefconfig
# report requested options the kernel did not accept
grep -E '^CONFIG_.*=[ym]' kernel/meridian.config | while read l; do grep -qx "$l" $S/.config || echo "NOT SET: $l"; done
make -C $S -j"${JOBS:-$(nproc)}" bzImage modules
rm -rf build/modules; make -C $S -s modules_install INSTALL_MOD_PATH="$PWD/build/modules" INSTALL_MOD_STRIP=1 DEPMOD=true
rm -f build/modules/lib/modules/*/build; depmod -b build/modules "$(ls build/modules/lib/modules)"
cp $S/arch/x86/boot/bzImage build/vmlinuz; ls -la build/vmlinuz; du -sh build/modules
