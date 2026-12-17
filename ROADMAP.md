# Standard 2.0 roadmap

## Candidate acceptance gates

1. Build twice from the same commit. Compare checksums and investigate
   differences. Verify both boot menus and boot Try OS on 4 GiB.
2. Check ALPHA GRUB, wallpaper, chime, handwriting, accessibility and GNOME
   Settings on first sign-in and after logout. Confirm installed artwork
   matches the chosen base. Test the fallback with both color schemes.
3. Boot disposable BIOS/MBR and UEFI/GPT disks. Exercise Calamares and
   reboot with and without Enter. Check media removal, boot order and logs.
4. Exercise removal only on backed-up VM clones. Include inactive Linux,
   mounted roots, multiple disks, encrypted volumes and Windows recovery.
   Require refusal on ambiguous layouts and verify Windows still boots.
   Mixed Windows/MBR removal remains unsupported.
5. Test RTL8192FU cold plug, hotplug, association and suspend on hardware.
   Confirm firmware loading, NetworkManager state and recommended drivers.

## Feature increments

| Feature | Current increment | Next verification or work |
|---|---|---|
| Fusion | Consent and format routing, Waydroid session startup | Test real samples and runtime provisioning |
| App Center | GTK frontend for Fusion and GNOME Software | Handle dependency prompts and unify installed history |
| Boost | Eco, Balanced, Turbo and optional ZRAM | Measure memory pressure, add Gaming and Ultra Lite with rollback |
| Island | Planned | Prototype keyboard-accessible notification actions |
| Motion | Base extension and animation preference | Check reduced motion and startup timing |
| Themes | Panel and GNOME layout switches | Save layouts and restore user customizations |
| Spaces | GNOME app routing and workspace controls | Add named activity presets |
| Connect | GSConnect and Bluetooth controls | Test pairing, transfers and revocation |
| Shield | GNOME privacy shortcut | Verify panel availability and add permission review |
| Hardware Center | Adapter diagnostics, scanning, driver review | Test on multiple chipsets and offline systems |
