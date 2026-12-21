# ALPHA Photos

Open an image from the launcher, drag it onto Photos, or select **Open With →
ALPHA Photos** in ALPHA Files. Opening one file browses supported images in its
folder. Opening several creates a collection from those files. Use the arrow
buttons or Left and Right to browse. **Show in ALPHA Files** reveals the active
file in its folder.

Use the toolbar to fit or zoom the image, rotate clockwise, drag a crop, or
adjust brightness and contrast. Image Information shows the format, dimensions,
size, modification time, and path. F11 toggles fullscreen, F5 starts or stops the
four-second slideshow, and Escape exits fullscreen or cancels a crop.

Photos supports local JPEG, PNG, WebP, GIF, BMP and TIFF files up to 48
megapixels. Sequences and multipage files show their first image. Previews are
limited to 2,560 pixels per side, with a six-entry, 40 MiB cache. Export renders
at full source resolution and writes PNG, JPEG or WebP. JPEG flattens
transparency onto white. Export retains compatible embedded RGB color profiles.
Exported files omit source EXIF and other auxiliary metadata.

**Save as New File** requires a new filename. **Overwrite Original** requires
confirmation and is available for supported single-image originals with a
matching PNG, JPEG or WebP extension. **Set as Wallpaper** writes a separate
local copy of the current edit for both GNOME appearance variants.

Build independently on Ubuntu 24.04 or newer with the packages listed in
`packaging/control` and the `desktop-file-utils` build dependency.

```sh
bash native-apps/photos/packaging/build.sh /tmp/alpha-photos.deb
bash native-apps/photos/tests/smoke.sh
```

The smoke test uses Pillow, Xvfb, Openbox and a private D-Bus session and home
directory. The package registers an image handler and leaves existing default
associations in place.
