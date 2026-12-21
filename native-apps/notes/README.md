# ALPHA Notes

Use Ctrl+N for a new note, Ctrl+O to open files, and Ctrl+S to save. Tabs keep
their own text, undo history, cursor, and syntax highlighting. Ctrl+F finds
text, Ctrl+H opens find and replace, and F3 moves to the next match. New notes
and Markdown files can be previewed with Ctrl+Shift+M. The preview renders
headings, lists, links, and inline formatting as GTK text. It displays link
labels and image descriptions without loading remote content.

Appearance preferences control the light or dark theme, editor font, and
line numbers. GtkSourceView selects highlighting from the filename. Unicode
text is supported with Sinhala font fallback. Notes opens and preserves
UTF-8 and BOM-marked UTF-16. Editing preserves each file’s first observed
line-ending style. The open limit is 16 MiB per document.

Recovery copies are written privately after edits and when leaving a dirty tab.
Notes reopens recovery copies at launch, and **Restore Drafts** can bring back
copies kept when a tab was closed. **Keep Draft** and **Discard** are separate
choices when closing unsaved notes. Named files autosave after a short pause
unless the preference is turned off. If the original changes or disappears,
Notes retains the recovery copy and offers **Save As** to write a new file.
Save As requires an unused filename.

Build independently with the dependencies in `packaging/control` and
`desktop-file-utils`. The GTK smoke uses Xvfb, Openbox, and a private D-Bus
session and application state directory.

```sh
bash native-apps/notes/packaging/build.sh /tmp/alpha-notes.deb
bash native-apps/notes/tests/smoke.sh
```

The package registers a text and Markdown handler while preserving existing
default associations.
