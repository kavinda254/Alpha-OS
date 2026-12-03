# ALPHA OS Standard first setup

Download both RAR volumes to one folder. Extract
`alpha-os-standard-installer-amd64.part1.rar` with WinRAR, 7-Zip, or UnRAR.
The extractor reads part 2 automatically. Verify the resulting ISO with
SHA256SUMS before writing it to a USB drive.

The installed GNOME desktop has its own animated ALPHA OS wordmark, original
chime, and a first-login setup for accessibility, time zone, location
permission, and appearance.

The **Remove installed Linux** menu can erase a dedicated MBR or GPT disk
with a supported single ext4 Linux installation. This clears the selected
disk's partition layout and boot files. Before erasing anything, the wizard
shows the target and requires typed confirmation. Existing supported ALPHA OS
and Windows UEFI/GPT setups still have the original alongside-removal options.
Encrypted roots, separate system filesystems, and unrecognized shared boot
layouts need separate handling.
