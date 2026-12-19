# ALPHA Files

ALPHA Files is a standalone Rust file explorer using GTK4, Libadwaita, GIO,
and the shared ALPHA design system.

## Run and test

Use Rust 1.85 or later, GTK 4.12 or later, and Libadwaita 1.4 or later. On
Ubuntu 24.04, install `libgtk-4-dev` and `libadwaita-1-dev`. Run these
commands from this directory.

```sh
cargo build --locked
cargo run --locked
cargo test --locked
bash tests/smoke.sh
```

Recent and Trash use GIO's GVfs backends. The GTK smoke test also needs
Xvfb, D-Bus, and `desktop-file-utils`. It uses a temporary home and a disposable
file association.

## Browse

- The sidebar opens Home, Recent, Favorites, the standard XDG folders, and
  Trash. Use the star beside the address bar to save the current folder.
  In Favorites, select a folder and use the star to remove it. Favorites are
  stored under `$XDG_CONFIG_HOME/alpha-files/` (usually `~/.config/alpha-files/`).
- Each tab keeps its current location, search and navigation history.
  Use the breadcrumbs to open a parent, or the edit button to enter an
  absolute path, a path relative to the current folder, or a GIO URI.
  Double-click a folder to browse it or a file to open it in its associated app.
- Search filters names in the current location. The view menu switches between
  grid and list, sets icon size, shows hidden files, and follows the desktop
  theme or forces light or dark. View options apply to the current session.
- Use **Ctrl+T** and **Ctrl+W** for tabs, **Ctrl+L** for the address bar,
  **Ctrl+F** for search, **Ctrl+R** for refresh, **Ctrl+H** for hidden files,
  and **Alt+Left** or **Alt+Right** for history.

GIO reads directory entries in cancellable batches. Grid and list views use
virtualized GTK widgets to limit work in large folders.
