"""Drive the packaged GTK application, including forced-exit recovery."""
import os
from pathlib import Path
import subprocess
import sys
import time

from documents import DraftStore
from notes import Adw, Gio, GLib, Gtk, Pango, application, read_config

root = Path(os.environ["ALPHA_NOTES_TEST_ROOT"])
directory = Path(os.environ["XDG_STATE_HOME"]) / "alpha/notes/drafts"
crash_text = "# Recover me\nසිංහල draft 👋"
crash_named = root / "recover this.md"
notes = root / "සිංහල.md"
script = root / "sample.py"


def until(label, condition):
    end = time.monotonic() + 8
    context = GLib.MainContext.default()
    while time.monotonic() < end:
        while context.pending():
            context.iteration(False)
        if result := condition():
            return result
        time.sleep(0.01)
    raise AssertionError(label)


def buffer_text(buffer):
    return buffer.get_text(*buffer.get_bounds(), True)


def file(path):
    return Gio.File.new_for_path(str(path))


def dialog():
    return next(item for item in Gtk.Window.get_toplevels()
                if isinstance(item, Adw.MessageDialog) and item.get_visible())


def respond(response):
    visible = dialog()
    visible.response(response)
    visible.destroy()


def widgets(widget):
    yield widget
    child = widget.get_first_child()
    while child:
        yield from widgets(child)
        child = child.get_next_sibling()


if "--crash-writer" in sys.argv:
    app = application()
    assert app.register() and not app.get_is_remote()
    app.activate()
    window = app.get_active_window()
    window.set_autosave(False)
    window.current_doc.buffer.set_text(crash_text)
    crash_named.write_text("Original\n", encoding="utf-8")
    window.open_files([file(crash_named)])
    window.current_doc.buffer.insert_at_cursor("Unsaved සිංහල changes\n")
    GLib.MainLoop().run()
    raise AssertionError("Expected forced exit")

child = subprocess.Popen([sys.executable, "-B", __file__, "--crash-writer"])
try:
    until("both recovery snapshots written", lambda: len(list(DraftStore(directory).recover())) == 2)
finally:
    child.kill()
    child.wait()
assert crash_named.read_text(encoding="utf-8") == "Original\n"
crash_named.write_text("Changed externally after crash\n", encoding="utf-8")

app = application()
assert app.register() and not app.get_is_remote()
app.activate()
window = app.get_active_window()
assert window.tab_view.get_n_pages() == 2
recovered = next(doc for doc in window.documents.values() if not doc.path)
named = next(doc for doc in window.documents.values() if doc.path == crash_named)
assert recovered.text() == crash_text and recovered.dirty
assert named.dirty and "Unsaved සිංහල" in named.text() and named.problem
assert not window.save_document(named)
assert crash_named.read_text(encoding="utf-8") == "Changed externally after crash\n"
copy = root / "Recovered named.md"
assert window.write_document(named, destination=copy)
assert copy.read_text(encoding="utf-8") == named.text()

notes.write_text("# සිංහල\n\nසටහන් café café. **Bold**.\n", encoding="utf-8")
script.write_text("def example():\n    return 1\n", encoding="utf-8")
desktop = next(item for item in Gio.AppInfo.get_all_for_type("text/markdown")
               if item.get_id() == "org.alpha.Notes.desktop")
assert desktop.launch([file(notes), file(script)], None)
until("desktop entry opened two extra tabs", lambda: window.tab_view.get_n_pages() == 4)
python = next(doc for doc in window.documents.values() if doc.path == script)
assert python.buffer.get_language().get_id() in ("python", "python3")
assert python.editor.get_show_line_numbers()
window.open_files([file(notes)])
doc = window.current_doc
assert doc.path == notes and doc.markdown and window.tab_view.get_n_pages() == 4
until("Unicode word count", lambda: doc.words == 5 and window.words_label.get_text() == "5 words")
window.lookup_action("preview").activate(None)
until("Markdown preview rendered", lambda: "Bold" in buffer_text(doc.preview.get_buffer()))
preview = doc.preview.get_buffer()
assert preview.get_start_iter().get_tags()[0].get_property("name") == "heading"
assert "*" not in buffer_text(preview)
window.lookup_action("replace").activate(None)
assert not doc.showing_preview
window.query.set_text("café")
window.replacement.set_text("තේ")
until("both Unicode matches", lambda: doc.search.get_occurrences_count() == 2)
assert window.replace_matches(False) == 1
until("remaining match", lambda: doc.search.get_occurrences_count() == 1)
assert window.replace_matches(True) == 1
assert doc.text().count("තේ") == 2 and doc.dirty
window.hide_search()
window.set_autosave(True)
until("named-file autosave", lambda: not doc.dirty)
assert notes.read_text(encoding="utf-8").count("තේ") == 2

doc.buffer.insert(doc.buffer.get_end_iter(), "\nProtected draft පැරණි")
notes.write_text("External writer wins\n", encoding="utf-8")
until("autosave detected conflict", lambda: bool(doc.problem))
assert notes.read_text(encoding="utf-8") == "External writer wins\n"
assert any(draft.id == doc.id and "Protected draft" in draft.text for draft in window.store.recover())

window.preferences()
controls = list(widgets(dialog().get_extra_child()))
theme = next(widget for widget in controls if isinstance(widget, Gtk.DropDown))
font = next(widget for widget in controls if isinstance(widget, Gtk.FontDialogButton))
numbers = next(widget for widget in controls if isinstance(widget, Gtk.CheckButton)
               and widget.get_label() == "Show line numbers")
theme.set_selected(2)
until("dark source scheme", lambda: doc.buffer.get_style_scheme().get_id() == "Adwaita-dark")
theme.set_selected(1)
until("light source scheme", lambda: doc.buffer.get_style_scheme().get_id() == "Adwaita")
font.set_font_desc(Pango.FontDescription.from_string("Noto Sans Sinhala 14"))
assert read_config()["notes_font"] == "Noto Sans Sinhala 14"
assert doc.editor.create_pango_layout("සිංහල සටහන්").get_unknown_glyphs_count() == 0
numbers.set_active(False)
assert not doc.editor.get_show_line_numbers() and not python.editor.get_show_line_numbers()
respond("close")

window.tab_view.set_selected_page(recovered.page)
window.tab_view.close_page(recovered.page)
respond("cancel")
assert recovered.page in window.documents
window.tab_view.close_page(recovered.page)
respond("keep")
assert recovered.page not in window.documents
assert window.restore_drafts() == 1
restored = next(item for item in window.documents.values() if item.id == recovered.id)
assert restored.text() == crash_text
window.tab_view.close_page(restored.page)
respond("discard")
assert all(draft.id != restored.id for draft in window.store.recover())
window.close()
respond("cancel")
assert not window.closing
window.close()
respond("keep")
assert window.closing
app.activate()
reopened = app.get_active_window()
assert len(reopened.documents) == 1 and reopened.current_doc.path == notes
assert "Protected draft" in reopened.current_doc.text() and reopened.current_doc.problem
reopened.close()
respond("discard")
assert not list(DraftStore(directory).recover())
print("ALPHA Notes GTK smoke passed, including forced-exit recovery and external-edit protection")
