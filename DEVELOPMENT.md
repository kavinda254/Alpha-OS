# Developing Standard 2.0

Run from the repository root on Ubuntu with Python 3.10 or later.

    bash standard/test.sh
    xvfb-run -a /usr/bin/python3 -B standard/smoke.py
    python3 standard/tools/inspect_alpha.py wifi
    python3 standard/tools/inspect_alpha.py disks

The GTK smoke test uses python3-gi, gir1.2-gtk-3.0, xvfb, xauth and
desktop-file-utils. For interactive checks use system Python as a desktop
user with standard/tools/center.py and one of apps, hardware or desktop.
Run standard/power/alpha_power.py for Boost. Review diagnostics before
sharing them, since they may identify hardware or networks.

## Candidate build

The Actions job runs on relevant pushes to standard-2.0-development.
Manual dispatch depends on GitHub having the workflow on its default branch.
Use a clean Ubuntu 24.04 amd64 runner with sudo, Git LFS and at least 31 GiB
free before fetching the base. If a hosted runner falls short, select a
larger runner. The build checks again for 24 GiB after checkout and packages.

To reproduce, use a disposable checkout of the desired development commit,
install the packages listed in .github/workflows/alpha-image.yml and run

    GIT_LFS_SKIP_SMUDGE=1 git clone --no-checkout https://github.com/kavinda254/Alpha-OS.git original
    git -C original checkout --detach 7f0ffb64aade9b71e3e7699ddd67632341ac9518
    git -C original lfs pull
    bash standard/build.sh

The base is pinned to the remover fix. Its checksum file verifies the input.
Only use trusted images. The script stages GNOME tools in alpha/installed
and patches the eject prompt in casper/filesystem. It uses the commit time
for packaging and keeps generated files separate. Tool versions can vary.
Bit-for-bit reproducibility requires comparison of two clean builds.

Inspect result/boot.txt, the BIOS and UEFI screenshots and OCR, then run
`(cd result && sha256sum -c SHA256SUMS)`. The workflow uploads temporary
artifacts only. A menu screenshot cannot establish a working kernel,
desktop, installer or reboot. See ROADMAP.md for acceptance tests.
