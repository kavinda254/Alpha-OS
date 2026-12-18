# ALPHA OS Standard 2.0 development status

## Current phase

Preparation complete on `standard-2.0-development`. Added persistent contributor
instructions and the [ALPHA Native Apps development checklist](docs/native-apps/checklist.md).
This phase covers documentation only.

## Previous checkpoint

- Monitor and Files ship as optional apps in candidate commit `255cb14`.
  Nested GNOME Wayland testing covered live Monitor graphs and a 256 MiB
  SHA256-verified Files copy, Trash restore and browsing 5,000 entries.
- GitHub Actions verified the candidate checksum, installed payload and BIOS/UEFI
  menus. Full installation and reboot of this candidate remain open.
  [Candidate build](https://github.com/kavinda254/Alpha-OS/actions/runs/50306745088)
- Settings, shortcut configuration and Store have local source drafts awaiting
  review, functional tests and packaging. Runtime install-and-launch validation
  through Fusion also remains open. See the [previous checkpoint](docs/native-apps/README.md)
  for feature coverage and evidence.

## Next task

When the next development phase is requested, start with Files operation tests
that remain open. Exercise cancellation during a real transfer, then exercise
drag-and-drop and permission-denied handling in a disposable GNOME Wayland
session. Verify source and destination state with SHA256 and record the results
before deciding whether to change the default file manager.
