# ALPHA Files

ALPHA Files is a standalone Rust file explorer using GTK4, Libadwaita, GIO,
and the shared ALPHA design system.

## Run and test

Use Rust 1.85 or later, GTK 4.12 or later, Libadwaita 1.4 or later, and
libarchive (`libarchive.so.13`), and the GTK4 VTE runtime. On Ubuntu 24.04,
install `libgtk-4-dev`, `libadwaita-1-dev`, `libarchive13t64`, and
`libvte-2.91-gtk4-0`. Install `qrencode` to use Quick Share. Run these
commands from this directory.

```sh
cargo build --locked
cargo run --locked
cargo test --locked
bash tests/smoke.sh
```

Recent, Trash, Network, and server connections use GIO's GVfs backends.
The GTK smoke tests also need `gvfs-backends`, Xvfb, D-Bus, Python 3,
`desktop-file-utils`, and `xdotool`. They use temporary homes, disposable
file and terminal associations, and a loopback WebDAV server. The Phase 12
smoke also uses `qrencode` and a private IPv4 interface for a same-host
download, plus loopback for an accelerated expiry check.

PDF previews use `/usr/bin/pdftoppm` from `poppler-utils`. Audio and video
use GTK’s media backend and installed codecs. On Ubuntu 24.04, install
`libgtk-4-media-gstreamer` and `gstreamer1.0-plugins-good`. The Peek smoke
also uses `gir1.2-gstreamer-1.0` to generate a disposable video.

## Browse

- The sidebar opens Home, Recent, Favorites, the standard XDG folders, and
  Trash. Use the star beside the address bar to save the current folder.
  In Favorites, select a folder and use the star to remove it. Favorites are
  stored under `$XDG_CONFIG_HOME/alpha-files/` (usually `~/.config/alpha-files/`).
- Each tab keeps its current location, search and navigation history.
  Use the breadcrumbs to open a parent, or the edit button to enter an
  absolute path, a path relative to the current folder, or a GIO URI.
  Double-click a folder to browse it or a file to open it in its associated app.
- Press **F3** for a second pane in the current tab, **F6** to switch focus,
  and **F5** to copy selected local files to the other pane. ALPHA Files
  restores up to 64 tabs, including their order, pane locations, and the
  selected tab. Background tabs load their folders when selected.
- Use **Ctrl+D** to bookmark the current folder and **Ctrl+Shift+B** to
  customize the sidebar. Built-in places can be reordered or hidden.
  Bookmarks and devices can be shown or hidden as groups.
- Use **Network** to browse available services, or **Ctrl+K** to connect to
  a server by URI, such as `smb://server/share` or `sftp://server`. The
  desktop prompts for credentials when necessary. USB drives, Windows NTFS
  volumes, and connected servers appear when exposed by the desktop storage
  services. Mount, unmount, and eject actions follow those services' permissions
  and capabilities. Local file operations are available on native mounts.
- Search matches names in the current folder. Open **Smart Search filters**
  beside the search field to combine file type, extension, modification date,
  and size. Dates are inclusive local calendar days in `YYYY-MM-DD` format.
  Sizes accept whole numbers in bytes, KiB, MiB, or GiB. Apply the filters or
  clear them from the same menu. The filters reset when you change folders.
- The view menu switches between grid and list, sets icon size, shows hidden
  files, and follows the desktop theme or forces light or dark. View options
  apply to the current session.
- Use **Ctrl+T** and **Ctrl+W** for tabs, **Ctrl+L** for the address bar,
  **Ctrl+F** for search, **Ctrl+R** for refresh, **Ctrl+H** for hidden files,
  and **Alt+Left** or **Alt+Right** for history.

GIO reads directory entries in cancellable batches. Grid and list views use
virtualized GTK widgets to limit work in large folders. The grid loads image
thumbnails for mapped tiles on up to two workers and caches up to 64 results.

## Work with files

Use the File Actions menu or right-click an item. Select several items with
**Ctrl+click** or **Shift+click**. With the file view focused, **Ctrl+A**
selects all visible items, **Ctrl+C** copies, **Ctrl+X** cuts, **Ctrl+V**
pastes, **F2** renames, and **Alt+Enter** opens Properties.

- Drag files onto a folder or onto empty space in a local directory to copy
  them. Use Cut and Paste or enter a destination path in **Move to Folder**
  to move them.
- **Paste and Keep Both** adds numbered suffixes for conflicting names.
  Rename, creation, and Trash restore protect existing names.
- **Delete** moves the selection to Trash. Restore from the top level of
  Trash to the original parent folder. **Shift+Delete** asks for confirmation
  before deleting the selection and any folder contents permanently.
- Properties shows file details and supports editing local Unix permission
  bits. Copy Path copies a local path or URI. Open With offers registered
  applications, and Open in Terminal uses an installed desktop terminal.
- **Shift+F2** opens **Smart Rename** for the selection. Use `{name}` for
  the original stem, `{ext}` for the original extension including the dot,
  and `{number}` for a zero-padded sequence. Double a brace to use it
  literally. The scrollable preview shows every proposed name. Files
  checks for collisions before applying the rename.
- Use **Folder Color and Label** to add a color and label to a location.
- **Ctrl+Alt+C** calculates SHA-256 for selected local files. Copy Checksums
  puts the digests and filenames on the clipboard.
- **Compress** creates `.zip` or `.tar.gz` archives from local files and
  folders. **Extract Archive** opens ZIP and TAR archives, including TAR
  compressed with gzip, bzip2, xz, or zstd when available. Files extracts
  into a private staging folder and publishes the result only after success.
  It rejects paths outside the output folder, links, and special files.

## Analyze storage and duplicates

Open **Storage Analyzer** from File Actions to see volume capacity and a bar
chart of allocated disk space for the current folder's largest entries.
The chart combines smaller entries under Other and counts hard-linked
file data once.

**Duplicate Finder** scans the current local folder recursively. It hashes
only files with matching sizes, using SHA-256. Choose a group, select copies
to remove, and confirm **Move to Trash**. Keep at least one matching file
unselected. Files rechecks both the retained and selected copies before
moving anything. Scans report skipped entries, stay on the current
filesystem, and avoid following symbolic links. Close a scan window to cancel.
Duplicate Finder can scan up to 100,000 distinct regular files at a time.

## Integrated Terminal

Choose **Integrated Terminal** from File Actions to open a native GTK4 VTE
panel below the browser in the active pane's current local directory. The
panel starts one shell and keeps up to 2,000 lines of scrollback. Close it
and reopen it to start a shell in another directory.
[VTE spawn API](https://gnome.pages.gitlab.gnome.org/vte/gtk4/method.Terminal.spawn_async.html)

## Quick Share

Select one local regular file and choose **Quick Share**. Choose the network
interface and select **Start Sharing** to make the file available. Copy the
link or scan the QR code from a device on the same private IPv4 subnet.
The link uses unencrypted HTTP and grants access to anyone on that subnet
who has it. Use it on a trusted local network. **Stop Sharing** closes the
listener. Links also expire after five minutes, including during a download.


## ALPHA Peek

Select files in the grid or list and press **Space**. With several files
selected, use the arrow buttons in the preview to move between them.
Press **Esc** to close Peek.

Peek displays raster images, the first PDF page, plain text and source code,
audio and video controls, and ZIP or TAR member listings. Media starts paused.
Peek reads local files and shows metadata for folders, links, unsupported types,
and remote locations. It uses read-only decoders, with a 128 KiB text cap and
32 MiB input cap for image, PDF and archive previews. Archive listings are
bounded and do not extract entries.

## ALPHA Drop

Open the shelf from the header or press **Ctrl+Shift+D**. Drag local files or
folders onto it from one or more locations, or use **Add to ALPHA Drop** from
File Actions. Select one or more shelf entries and drag them into a destination
folder. The shelf holds up to 256 references for the current session.

**Copy** is the default and leaves the source and shelf entry available.
Select **Move** to move the selected entries into a folder in ALPHA Files.
The transfer manager handles conflicts and removes each shelf entry after its
move succeeds. Use an entry’s remove button to clear the reference from the
shelf while keeping the file in its source folder.

## Manage transfers

Open **Transfers** in the header to see queued and active copies and moves.
The panel shows the current file, percentage, file count, remaining bytes,
streaming speed and estimated time left. A same-filesystem move uses an atomic
rename, so it can complete without streaming data.

Two jobs can run at once. Paused jobs and jobs waiting on conflicts keep their
slots. Pause takes effect between I/O operations. Resume continues from the
same stream. Cancel removes an unpublished copy and leaves completed items
in place. When a name conflicts, choose **Skip** or **Keep Both** in the panel.

Copies stream in bounded chunks to a private staging folder and publish
atomically. Copied folders use owner-only directory permissions. A move across
filesystems publishes its copy before moving the original to Trash. If Trash
is unavailable, the original stays in place. If the process is forcibly
terminated or a volume becomes inaccessible, a hidden staging directory can
remain on that volume.

Enable **Show transfers in ALPHA Island** in View Options to show the active
and queued count in the ALPHA Island extension. The Island action opens the
transfer panel. Files exposes only counts for this integration.
