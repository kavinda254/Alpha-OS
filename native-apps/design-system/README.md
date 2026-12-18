# ALPHA Native Apps design system

`alpha-design` is a reusable Rust library for GTK4 and Libadwaita. The
standalone preview exercises navigation, search, progress, appearance and
motion controls. Its settings last for the preview session.

## Run the preview

Use Rust 1.85 or newer, GTK 4.12 or newer and Libadwaita 1.4 or newer. On
Ubuntu 24.04, the native development packages are `libgtk-4-dev` and
`libadwaita-1-dev`. Run these commands from this directory with a recent Cargo:

```sh
cargo run --locked --bin alpha-design-preview
GSK_RENDERER=cairo GSETTINGS_BACKEND=memory GTK_A11Y=none G_DEBUG=fatal-warnings \
  xvfb-run -a dbus-run-session -- cargo test --locked --bin alpha-design-preview
```

The test requires Xvfb and D-Bus. It opens the preview, filters the catalog,
runs the progress demo, switches themes and accents, checks motion settings,
and exercises the sidebar and cards in wide and compact layouts.

## Reuse in another ALPHA app

Add `alpha-design` as a Cargo path dependency. Call `install_styles` once at
application startup after GTK is initialized. Create an `AppWindow` and use
`add_page` with stable, unique page names. Add header actions through `header`
and pass horizontal card groups to `stack_on_compact` before presenting the
window. The sidebar becomes an overlay and card groups stack at 800 scaled
pixels or below.

Use the card, button, switch, search, progress and badge constructors with
native GTK signals and models. `set_theme` and `set_reduced_motion` update
application-wide GTK and Libadwaita settings. The default theme and the
reset motion setting follow the desktop. `set_accent` styles a window with
Royal Blue, Electric Blue or Cyan. Use `revealer` for optional content with a
short transition that follows GTK's animation setting. Keep the status text
on badges so state is legible without color cues.

The stylesheet scopes the official ALPHA palette and rounded components to
ALPHA windows. Midnight Navy is the dark canvas and the sidebar background,
Dark Surface is the dark card background, and Light Surface is the light
canvas. Existing app icons are kept in the native-app packaging directory.
See the [native-app copyright notice](../COPYRIGHT) for attribution.
