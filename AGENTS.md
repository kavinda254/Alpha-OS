# ALPHA OS contributor instructions

Work on standard-2.0-development. Keep installer archives, release checksums,
branch history and existing releases intact. Never combine split volumes from
different commits. Use a fresh build checkout and check disk space first.

Run `bash standard/test.sh` from the repository root. Run the GTK smoke test
for interface changes. Keep destructive disk tests confined to throwaway VMs
with synthetic disks. Preserve Windows recovery, EFI and user partitions.
Do not treat a filesystem signature as permission to remove a partition.

Preserve GNOME, Try OS, Calamares, ALPHA GRUB, artwork, the handwriting
animation and sound preferences. Record which checks actually ran and
distinguish firmware menu tests from complete installations.
