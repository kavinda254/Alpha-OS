# Native application references

Upstream review on 18 December 2026. These are project claims and source observations. No reference application was built or benchmarked here.

| Project | Architecture and build | Linux, performance and reuse | License reported upstream |
|---|---|---|---|
| [Argus](https://github.com/Ray-lea/Argus) | Rust with Windows MSVC targets, Windows APIs through windows-rs, GPUI Kit controls and plots | Windows implementation. No supported GNOME Wayland backend identified. History and dashboard navigation informed Monitor. | [AGPL-3.0-or-later](https://github.com/Ray-lea/Argus/blob/main/Cargo.toml) |
| [RustyFiles](https://github.com/gelenmedya/rustyfiles) | Rust, Cargo and [rf-gpui](https://github.com/gelenmedya/rustyfiles/releases), platform-specific shell integration | [Vendor](https://rustyfiles.com/) lists Windows 11 and macOS beta with Linux in progress. Large cached folders and queued transfers informed Files. No verified Linux or Wayland release. | MIT |
| [Mission Center](https://gitlab.com/mission-center-devs/mission-center) | Rust, GTK4, Adwaita, separate data gathering, Cargo and Meson. Consult [package dependencies](https://archlinux.org/packages/extra/x86_64/mission-center/) for the selected revision. | [Linux GTK application](https://flathub.org/apps/io.missioncenter.MissionCenter) with per-device histories. GTK supports Wayland. Hardware counters depend on drivers. | GPL-3.0-or-later per Arch |
| [Resources](https://github.com/nokyan/resources) | Rust GTK4 and Adwaita, Cargo and Meson. [Flatpak manifest](https://github.com/flathub/net.nokyan.Resources) documents build dependencies. | Native Linux GTK, suitable for GNOME Wayland. Separate process and application views help avoid conflating processes with apps. | GPL-3.0 per repository |
| [COSMIC Files](https://github.com/pop-os/cosmic-files) | Rust and libcosmic. [Cargo features](https://github.com/pop-os/cosmic-files/blob/master/Cargo.toml) include Wayland and GPU rendering. | Linux Wayland client, with desktop-specific integrations. Considered asynchronous I/O and multi-location navigation. No COSMIC shell dependency added. | GPL-3.0-only |
| [Nautilus](https://gitlab.gnome.org/GNOME/nautilus) | GNOME C, GLib, GIO, GTK4, Adwaita, Meson and Ninja. [GNOME mirror build definition](https://github.com/GNOME/nautilus/blob/main/meson.build) also lists image, archive and portal dependencies. | Native GNOME Wayland fallback for mounted storage, advanced transfers and sharing. Reused distribution GIO and GVfs services. | GPL-3.0-or-later per build definition |

The RustyFiles website reports 52 MB private memory in a Windows test involving 100,000 cached entries. Private memory on Windows and PSS on Linux use different accounting. Comparable idle PSS for all six upstream projects remains unknown. No performance ranking is inferred. Direct GitLab access was limited, so the GNOME mirror and Mission Center distribution metadata supplement the projects' pages.

## Dependencies and licensing

No source code, logos or other assets from those six projects were incorporated. Their authors retain their rights. Preserve MIT copyright and permission notices on reuse. For GPL and AGPL redistribution, review the exact revision and compatible licensing, include notices and license text and provide corresponding source as required. Modified AGPL software offered over a network can additionally require a source offer to remote users. See the [GPL](https://www.gnu.org/licenses/gpl-3.0.html), [AGPL](https://www.gnu.org/licenses/agpl-3.0.html) and [MIT terms](https://opensource.org/license/mit). No upstream patch was submitted.

The new code uses system packages. GTK, GLib/GIO, libadwaita, VTE, PyGObject and Cairo supply the native UI. psutil supplies process, I/O and sensor APIs. Poppler utilities, File Roller and GVfs are separate executables or services. Retain the distribution copyright files and satisfy source obligations for the exact binaries shipped. The package includes the project's copyright notice. This work does not choose an open-source license for the owner's original code or grant redistribution rights for existing proprietary branding.

## Cloud and devices

[GNOME Online Accounts](https://release.gnome.org/46/) added OneDrive via Microsoft 365. Google Drive and other available GVfs providers depend on the installed release, enabled provider and account permissions. Files lists active mounts using GVolumeMonitor and opens GIO URIs. It stores no provider credentials and implements no sync engine. Network transfers, cloud writes and physical phone or USB access require separate validation. Use Nautilus for these operations during development.
