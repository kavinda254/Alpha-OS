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

## Development workflow

- Work only on the requested development phase.
- Maintain [DEVELOPMENT_STATUS.md](DEVELOPMENT_STATUS.md).
- Read previous progress before starting.
- Avoid repeating completed audits.
- Avoid unnecessary repository-wide searches.
- Reuse existing build caches and dependencies.
- Run targeted tests instead of full OS tests. Continue to run `bash standard/test.sh` and the GTK smoke test for interface changes as required above.
- Do not rebuild the ISO unless explicitly requested.
- Keep final reports under 150 words.
- Save completed changes in logical local commits.
- Record unfinished work and the next task.
- Preserve existing ALPHA OS designs and functionality.
- Do not create placeholder applications.
- Do not claim untested functionality works.
- Prefer lightweight native Linux technologies.
- Optimize for 4 GB RAM.
