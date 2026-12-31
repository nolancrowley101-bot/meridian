#!/bin/bash
# One image that starts from a DVD, a USB stick or a virtual machine, on both BIOS and UEFI.
set -euo pipefail
cd "$(dirname "$0")/.."
B=build I=build/iso
rm -rf $I; mkdir -p $I/boot/{install,grub}
# the system starts with a list of the images that belong to it, so that a version can never open those of another
IMAGES="drivers hardware openclaw voice devtools"; L=build/list; rm -rf $L; mkdir -p $L/etc/meridian
for n in $IMAGES; do echo "$n $(sha256sum $B/$n.img | cut -c1-16)"; cp $B/$n.img $I/boot/; done > $L/etc/meridian/images; echo "ai $(cat $B/devtools/opt/ai/id)" >> $L/etc/meridian/images
# where the makers of the AI tools publish them, with checksums: Claude Code is not on the disc
python3 -I scripts/ai-tools.py > $B/ai.json; cp $B/ai.json $L/etc/meridian/
(cat $B/system.img; cd $L; find etc | sort | cpio -o -H newc -R 0:0 --quiet | zstd -q -15) > $I/boot/system.img; cp $L/etc/meridian/images $B/images
cp $B/vmlinuz $I/boot/; if unsquashfs -l $I/boot/devtools.img | grep -qE '@anthropic-ai/.'; then echo "Claude Code may not be on the disc; run scripts/build-devtools.sh" >&2; exit 1; fi; V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1); sed "s/@VERSION@/$V/" boot/live.cfg > $I/boot/grub/grub.cfg; cp boot/installed.cfg $I/boot/install/grub.cfg
MODS="part_gpt part_msdos fat ext2 normal search search_fs_file configfile loadenv linux all_video echo test minicmd reboot halt gzio ls"
grub-mkimage -O i386-pc -p /boot/grub -c boot/find.cfg -o $I/boot/install/core.img $MODS biosdisk vbe vga
grub-mkimage -O x86_64-efi -p /EFI/meridian -c boot/find.cfg -o $I/boot/install/BOOTX64.EFI $MODS efi_gop efi_uga
cp /usr/lib/grub/i386-pc/boot.img $I/boot/install/
# the licence texts, and where the source of everything is, go along with the disc
scripts/get-licences.sh all; rm -rf $B/legal; mkdir $B/legal; python3 -I scripts/licences.py $B/legal "$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"; cp $B/legal/{SOURCES.md,licences.tar.xz} $I/
grub-mkrescue -o $B/meridian.iso --locales= --fonts= --themes= --install-modules="$MODS iso9660" $I -- -volid MERIDIAN_LIVE > $B/iso.log 2>&1 || { tail -20 $B/iso.log; exit 1; }
ls -la $B/meridian.iso | awk '{print $NF": "$5" bytes"}'
