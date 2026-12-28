#!/bin/bash
# One image that starts from a DVD, a USB stick or a virtual machine, on both BIOS and UEFI.
set -euo pipefail
cd "$(dirname "$0")/.."
B=build I=build/iso
rm -rf $I; mkdir -p $I/boot/{install,grub}
cp $B/vmlinuz $B/system.img $B/openclaw.img $B/devtools.img $I/boot/; cp boot/live.cfg $I/boot/grub/grub.cfg; cp boot/installed.cfg $I/boot/install/grub.cfg
MODS="part_gpt part_msdos fat ext2 normal search search_fs_file configfile linux all_video echo test minicmd reboot halt gzio ls"
grub-mkimage -O i386-pc -p /boot/grub -c boot/find.cfg -o $I/boot/install/core.img $MODS biosdisk vbe vga
grub-mkimage -O x86_64-efi -p /EFI/meridian -c boot/find.cfg -o $I/boot/install/BOOTX64.EFI $MODS efi_gop efi_uga
cp /usr/lib/grub/i386-pc/boot.img $I/boot/install/
grub-mkrescue -o $B/meridian.iso --locales= --fonts= --themes= --install-modules="$MODS iso9660" $I -- -volid MERIDIAN_LIVE > $B/iso.log 2>&1 || { tail -20 $B/iso.log; exit 1; }
ls -la $B/meridian.iso | awk '{print $NF": "$5" bytes"}'
