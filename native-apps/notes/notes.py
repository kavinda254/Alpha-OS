"""ALPHA Notes with GtkSourceView editing, autosave and recovery."""
from concurrent.futures import CancelledError, ThreadPoolExecutor
from hashlib import sha256
import os
from pathlib import Path
import sys
from uuid import uuid4

import gi

from design import Adw, Gdk, Gio, GLib, Gtk, Pango, Window, box, btn, label, read_config, save

gi.require_version("GtkSource", "5")
from gi.repository import GtkSource

from documents import (ConflictError, Draft, DraftStore, TextFormat, display, overwrite_checked,
                       read_document, save_new, word_count)
from markdown_preview import render

APP_ID = "org.alpha.Notes"
IO_ERRORS = (OSError, ValueError, GLib.Error)
DRAFT_DELAY_MS = 450
AUTOSAVE_DELAY_MS = 1800
DEFAULT_FONT = "Monospace 12"

GtkSource.init()


class Document:
    def __init__(self, window, text, path, name, fmt, base, draft_id=None):
        self.id = draft_id or uuid4().hex
        self.path = path
        self.name = name
        self.format = fmt
        self.base = base
        self.page = None
        self.journal_timer = self.save_timer = 0
        self.revision = 0
        self.journal_revision = 0 if draft_id else -1
        self.words_revision = self.preview_revision = -1
        self.words = None
        self.problem = ""
        self.dialog_open = False

        self.buffer = GtkSource.Buffer(highlight_syntax=True, implicit_trailing_newline=False)
        self.buffer.set_enable_undo(False)
        self.buffer.set_text(text)
        self.buffer.set_enable_undo(True)
        self.buffer.set_modified(draft_id is not None)
        self.editor = GtkSource.View.new_with_buffer(self.buffer)
        self.editor.set_wrap_mode(Gtk.WrapMode.WORD_CHAR)
        self.editor.set_left_margin(10)
        self.editor.set_right_margin(10)
        self.editor.set_top_margin(12)
        self.editor.set_bottom_margin(12)
        self.editor.add_css_class("alpha-notes-editor")
        self.editor.update_property([Gtk.AccessibleProperty.LABEL], ["Document Editor"])
        self.search_settings = GtkSource.SearchSettings(wrap_around=True)
        self.search = GtkSource.SearchContext.new(self.buffer, self.search_settings)
        self.search.connect("notify::occurrences-count", lambda *_: window.update_matches())
        self.buffer.connect("changed", lambda *_: window.edited(self))
        self.buffer.connect("modified-changed", lambda *_: window.modified(self))
        self.buffer.connect("notify::cursor-position", lambda *_: window.update_cursor())

        self.preview = Gtk.TextView(editable=False, cursor_visible=False, wrap_mode=Gtk.WrapMode.WORD_CHAR,
                                    left_margin=24, right_margin=24, top_margin=18, bottom_margin=18)
        self.preview.update_property([Gtk.AccessibleProperty.LABEL], ["Markdown Preview"])
        target = self.preview.get_buffer()
        target.create_tag("heading", weight=Pango.Weight.BOLD, scale=1.6)
        target.create_tag("subheading", weight=Pango.Weight.BOLD, scale=1.25)
        target.create_tag("strong", weight=Pango.Weight.BOLD)
        target.create_tag("em", style=Pango.Style.ITALIC)
        target.create_tag("code", family="monospace")
        target.create_tag("link", underline=Pango.Underline.SINGLE)
        target.create_tag("blockquote", left_margin=18, style=Pango.Style.ITALIC)
        target.create_tag("muted", style=Pango.Style.ITALIC)
        self.stack = Gtk.Stack(vexpand=True, hexpand=True)
        self.stack.add_named(Gtk.ScrolledWindow(child=self.editor), "editor")
        self.stack.add_named(Gtk.ScrolledWindow(child=self.preview), "preview")
        self.stack.set_visible_child_name("editor")
        self.banner = Adw.Banner(button_label="Save As…", use_markup=False)
        self.banner.connect("button-clicked", lambda *_: window.choose_destination(self))
        self.content = box(self.banner, self.stack, vertical=True, gap=0)
        self.set_language()

    @property
    def dirty(self):
        return self.buffer.get_modified()

    @property
    def markdown(self):
        language = self.buffer.get_language()
        return language is not None and language.get_id() == "markdown"

    @property
    def showing_preview(self):
        return self.stack.get_visible_child_name() == "preview"

    def set_language(self):
        manager = GtkSource.LanguageManager.get_default()
        language = (manager.guess_language(display(self.path.name), None) if self.path
                    else manager.get_language("markdown"))
        self.buffer.set_language(language)
        if not self.markdown:
            self.stack.set_visible_child_name("editor")

    def text(self):
        return self.buffer.get_text(*self.buffer.get_bounds(), True)

    def snapshot(self):
        return Draft(self.id, self.text(), self.path, self.name, self.format, self.base)

    def cancel_timers(self):
        for name in ("journal_timer", "save_timer"):
            if timer := getattr(self, name):
                GLib.source_remove(timer)
                setattr(self, name, 0)

    def paint_preview(self, spans):
        # Populate a detached buffer so GTK lays out the preview only once.
        buffer = Gtk.TextBuffer(tag_table=self.preview.get_buffer().get_tag_table())
        buffer.set_text("".join(text for text, _tags in spans))
        offset = 0
        for text, tags in spans:
            end = offset + len(text)
            if tags:
                start_iter = buffer.get_iter_at_offset(offset)
                end_iter = buffer.get_iter_at_offset(end)
                for tag in tags:
                    buffer.apply_tag_by_name(tag, start_iter, end_iter)
            offset = end
        self.preview.set_buffer(buffer)


class NotesWindow(Window):
    def __init__(self, app, *, draft_directory=None):
        super().__init__(app, "Notes", sidebar=False)
        self.set_default_size(950, 670)
        self.documents = {}
        self.current_doc = None
        self.untitled = 0
        self.closing = False
        self.window_dialog = False
        self.autosave_enabled = read_config().get("notes_autosave", True)
        self.stats_timer = 0
        self.analysis = ThreadPoolExecutor(max_workers=1, thread_name_prefix="notes-preview")
        self.pending = None
        self.store = DraftStore(draft_directory or Path(GLib.get_user_state_dir()) / "alpha/notes/drafts")
        self.tab_view = Adw.TabView(vexpand=True)
        self.tab_view.connect("notify::selected-page", self.selected)
        self.tab_view.connect("close-page", self.close_page)
        self.tabs = Adw.TabBar(view=self.tab_view, autohide=False)
        self.main.add_top_bar(self.tabs)

        self.title = Adw.WindowTitle(title="ALPHA Notes")
        self.head.set_title_widget(self.title)
        self.head.pack_start(self.action_button("new", "New Note", "document-new-symbolic"))
        self.head.pack_start(self.action_button("open", "Open File", "document-open-symbolic"))
        self.head.pack_end(self.action_button("save", "Save", "document-save-symbolic"))
        menu = Gio.Menu()
        for text, action in (("Save As…", "save-as"), ("Restore Drafts", "restore"),
                             ("Find", "find"), ("Find and Replace", "replace"),
                             ("Markdown Preview", "preview"), ("Close Tab", "close-tab")):
            menu.append(text, "win." + action)
        self.head.pack_end(Gtk.MenuButton(icon_name="open-menu-symbolic", menu_model=menu,
                                          tooltip_text="Notes Actions"))

        self.actions()
        self.build_search()
        self.overlay = Adw.ToastOverlay(child=box(self.search_panel, self.tab_view, vertical=True, gap=0))
        self.main.set_content(self.overlay)
        self.words_label = label("")
        self.cursor_label = label("")
        footer = Gtk.CenterBox(start_widget=self.words_label, end_widget=self.cursor_label,
                               margin_start=10, margin_end=10, margin_top=5, margin_bottom=5)
        self.main.add_bottom_bar(footer)

        self.editor_css = Gtk.CssProvider()
        Gtk.StyleContext.add_provider_for_display(self.get_display(), self.editor_css, 601)
        self.manager = Adw.StyleManager.get_default()
        self.theme_handler = self.manager.connect("notify::dark", self.theme_changed)
        self.apply_editor_preferences()
        self.connect("close-request", self.close_requested)
        drop = Gtk.DropTarget.new(Gdk.FileList, Gdk.DragAction.COPY)
        drop.connect("drop", lambda _drop, files, _x, _y: self.open_files(files.get_files()))
        self.add_controller(drop)

    def actions(self):
        for name, callback, keys in (
            ("new", self.new_note, ["<Primary>n", "<Primary>t"]),
            ("open", self.choose_files, ["<Primary>o"]),
            ("save", lambda: self.save_document(self.current_doc), ["<Primary>s"]),
            ("save-as", lambda: self.choose_destination(self.current_doc), ["<Primary><Shift>s"]),
            ("restore", self.restore_drafts, []),
            ("find", lambda: self.show_search(False), ["<Primary>f"]),
            ("replace", lambda: self.show_search(True), ["<Primary>h"]),
            ("next-match", lambda: self.find(False), ["F3"]),
            ("previous-match", lambda: self.find(True), ["<Shift>F3"]),
            ("close-tab", lambda: self.tab_view.close_page(self.current_doc.page), ["<Primary>w"]),
            ("hide-search", self.hide_search, ["Escape"]),
        ):
            action = Gio.SimpleAction.new(name, None)
            action.connect("activate", lambda *_, run=callback: run())
            self.add_action(action)
            self.get_application().set_accels_for_action("win." + name, keys)
        preview = Gio.SimpleAction.new_stateful("preview", None, GLib.Variant("b", False))
        preview.connect("activate", lambda *_: self.toggle_preview())
        self.add_action(preview)
        self.get_application().set_accels_for_action("win.preview", ["<Primary><Shift>m"])

    def action_button(self, name, title, icon):
        widget = Gtk.Button(action_name="win." + name, icon_name=icon, tooltip_text=title)
        widget.update_property([Gtk.AccessibleProperty.LABEL], [title])
        return widget

    def message(self, text):
        toast = Adw.Toast.new(text)
        toast.set_use_markup(False)
        self.overlay.add_toast(toast)

    def add_document(self, text="", path=None, name=None, fmt=TextFormat(), base=None, draft_id=None):
        if name is None:
            if path:
                name = display(path.name)
            else:
                names = {doc.name for doc in self.documents.values()}
                while name is None or name in names:
                    self.untitled += 1
                    name = f"Untitled {self.untitled}" if self.untitled > 1 else "Untitled"
        doc = Document(self, text, path, name, fmt, base, draft_id)
        page = self.tab_view.append(doc.content)
        doc.page = page
        self.documents[page] = doc
        self.apply_source_preferences(doc)
        self.update_document(doc)
        self.tab_view.set_selected_page(page)
        self.selected()
        return doc

    def new_note(self):
        return self.add_document()

    def selected(self, *_):
        if self.closing:
            return
        doc = self.documents.get(self.tab_view.get_selected_page())
        if self.current_doc and self.current_doc is not doc:
            previous = self.current_doc
            previous.search_settings.set_search_text(None)
            if previous.dirty:
                self.keep_draft(previous)
        self.current_doc = doc
        if doc:
            self.apply_search()
            self.update_document(doc)
            if not self.search_panel.get_visible() and not doc.showing_preview:
                doc.editor.grab_focus()
        self.update_actions()
        self.update_cursor()
        self.schedule_stats()

    def choose_files(self):
        dialog = Gtk.FileDialog(title="Open Files")
        dialog.open_multiple(self, None, self.files_chosen)

    def files_chosen(self, dialog, result):
        try:
            self.open_files(dialog.open_multiple_finish(result))
        except GLib.Error as error:
            self.dialog_error(error)

    def dialog_error(self, error):
        if not error.matches(Gtk.dialog_error_quark(), Gtk.DialogError.DISMISSED):
            self.message(error.message)

    def open_files(self, files):
        opened = False
        for file in files:
            try:
                location = file.get_path()
                if location is None:
                    raise ValueError("Choose a local text file.")
                path = Path(os.path.realpath(location, strict=True))
                existing = next((doc for doc in self.documents.values() if doc.path == path), None)
                if existing:
                    self.tab_view.set_selected_page(existing.page)
                else:
                    source = read_document(path)
                    self.add_document(source.text, path, fmt=source.format, base=source.fingerprint)
                opened = True
            except IO_ERRORS as error:
                self.message(str(error))
        return opened

    def edited(self, doc):
        if self.closing:
            return
        doc.revision += 1
        if not doc.journal_timer:
            doc.journal_timer = GLib.timeout_add(DRAFT_DELAY_MS, self.journal_due, doc)
        if doc.save_timer:
            GLib.source_remove(doc.save_timer)
            doc.save_timer = 0
        if doc.path and not doc.problem and self.autosave_enabled:
            doc.save_timer = GLib.timeout_add(AUTOSAVE_DELAY_MS, self.autosave_due, doc)
        if doc is self.current_doc:
            self.schedule_stats()
        self.update_document(doc)

    def journal_due(self, doc):
        doc.journal_timer = 0
        if doc.dirty:
            self.keep_draft(doc)
        else:
            self.clear_draft(doc)
        return GLib.SOURCE_REMOVE

    def autosave_due(self, doc):
        doc.save_timer = 0
        if doc.dirty and self.autosave_enabled:
            self.save_document(doc, automatic=True)
        return GLib.SOURCE_REMOVE

    def keep_draft(self, doc):
        if doc.journal_revision == doc.revision:
            return True
        try:
            self.store.put(doc.snapshot())
        except IO_ERRORS as error:
            self.message(f"Could not keep the recovery copy. {error}")
            return False
        doc.journal_revision = doc.revision
        return True

    def clear_draft(self, doc):
        if doc.journal_revision < 0:
            return True
        try:
            self.store.remove(doc.id)
        except IO_ERRORS as error:
            self.message(f"Could not remove the recovery copy. {error}")
            return False
        doc.journal_revision = -1
        return True

    def restore_drafts(self, inform=True):
        active = {doc.id for doc in self.documents.values()}
        recovered = 0
        for draft in self.store.recover():
            if draft.id in active:
                continue
            original = None
            if draft.path:
                try:
                    original = read_document(draft.path)
                except IO_ERRORS:
                    pass
                if original and original.fingerprint == sha256(draft.format.encode(draft.text)).hexdigest():
                    try:
                        self.store.remove(draft.id)
                    except IO_ERRORS as error:
                        self.message(str(error))
                    continue
            doc = self.add_document(draft.text, draft.path, draft.title, draft.format, draft.base, draft.id)
            if draft.path and (original is None or original.fingerprint != draft.base):
                doc.problem = "The original changed or is unavailable. Save a copy to keep these edits."
                self.update_document(doc)
            recovered += 1
        if inform:
            self.message(f"Restored {recovered} {'draft' if recovered == 1 else 'drafts'}."
                         if recovered else "No drafts to restore.")
        return recovered

    def save_document(self, doc, *, automatic=False):
        if doc is None:
            return False
        if not doc.path:
            if not automatic:
                self.choose_destination(doc)
            return False
        if not doc.dirty:
            return True
        return self.write_document(doc, automatic=automatic)

    def choose_destination(self, doc, complete=None):
        if doc is None or doc.dialog_open:
            if complete:
                complete(False)
            return
        doc.dialog_open = True
        if doc.path:
            name = f"{display(doc.path.stem)}-copy{display(doc.path.suffix)}"
        else:
            name = doc.name + ".md"
        dialog = Gtk.FileDialog(title="Save As", initial_name=name)
        if doc.path:
            dialog.set_initial_folder(Gio.File.new_for_path(str(doc.path.parent)))

        def chosen(picker, result):
            doc.dialog_open = False
            success = False
            try:
                destination = picker.save_finish(result).get_path()
                if destination is None:
                    raise ValueError("Choose a local destination.")
                if doc.page in self.documents:
                    success = self.write_document(doc, destination=Path(destination))
            except GLib.Error as error:
                self.dialog_error(error)
            except ValueError as error:
                self.message(str(error))
            if complete:
                complete(success)

        dialog.save(self, None, chosen)

    def write_document(self, doc, *, destination=None, automatic=False):
        if doc.dirty:
            self.keep_draft(doc)
        try:
            data = doc.format.encode(doc.text())
            if destination:
                fingerprint = save_new(destination, data)
            else:
                fingerprint = overwrite_checked(doc.path, data, doc.base)
        except IO_ERRORS as error:
            if destination is None:
                doc.problem = error.message if isinstance(error, GLib.Error) else str(error)
                self.update_document(doc)
            if not automatic:
                self.message(str(error))
            return False

        # Update the base only after the disk commit succeeds.
        if destination:
            doc.path = destination
            doc.name = display(destination.name)
            doc.set_language()
        doc.base = fingerprint
        doc.problem = ""
        doc.cancel_timers()
        self.clear_draft(doc)
        doc.buffer.set_modified(False)
        self.update_document(doc)
        self.update_actions()
        if not automatic:
            self.message("Saved")
        return True

    def update_document(self, doc):
        if not doc.page:
            return
        doc.page.set_title(doc.name)
        doc.page.set_tooltip(GLib.markup_escape_text(display(doc.path) if doc.path else doc.name))
        icon = Gio.ThemedIcon.new("document-save-symbolic") if doc.dirty else None
        doc.page.set_indicator_icon(icon)
        doc.page.set_indicator_tooltip("Unsaved changes" if doc.dirty else "")
        doc.banner.set_title(doc.problem)
        doc.banner.set_revealed(bool(doc.problem))
        if doc is self.current_doc:
            self.title.set_subtitle(doc.name + (" • Unsaved" if doc.dirty else ""))

    def modified(self, doc):
        if self.closing:
            return
        if not doc.dirty:
            self.clear_draft(doc)
        self.update_document(doc)

    def update_actions(self):
        doc = self.current_doc
        for name in ("save", "save-as", "find", "replace", "close-tab"):
            self.lookup_action(name).set_enabled(doc is not None)
        self.lookup_action("preview").set_enabled(doc is not None and doc.markdown)
        self.lookup_action("preview").set_state(GLib.Variant("b", bool(doc and doc.showing_preview)))
        self.lookup_action("hide-search").set_enabled(self.search_panel.get_visible())

    def build_search(self):
        self.query = Gtk.SearchEntry(placeholder_text="Find in Document", hexpand=True)
        self.query.connect("search-changed", lambda *_: self.apply_search())
        self.query.connect("activate", lambda *_: self.find(False))
        self.query.connect("stop-search", lambda *_: self.hide_search())
        self.case = Gtk.ToggleButton(label="Aa", tooltip_text="Match Case")
        self.case.update_property([Gtk.AccessibleProperty.LABEL], ["Match Case"])
        self.case.connect("toggled", lambda *_: self.apply_search())
        self.match_label = label("")
        self.replacement = Gtk.Entry(placeholder_text="Replace With", hexpand=True)
        self.replacement.connect("activate", lambda *_: self.replace_matches(False))
        self.replace_row = box(self.replacement, btn("Replace", lambda: self.replace_matches(False)),
                               btn("Replace All", lambda: self.replace_matches(True)), gap=4)
        row = box(self.query, self.case, btn("Previous Match", lambda: self.find(True), "go-up-symbolic"),
                  btn("Next Match", lambda: self.find(False), "go-down-symbolic"),
                  btn("Close Search", self.hide_search, "window-close-symbolic"), gap=4)
        self.search_panel = box(row, self.replace_row, self.match_label, vertical=True, pad=6, gap=4)
        self.search_panel.set_visible(False)

    def show_search(self, replace):
        if self.current_doc.showing_preview:
            self.toggle_preview()
        self.search_panel.set_visible(True)
        self.replace_row.set_visible(replace)
        self.update_actions()
        self.apply_search()
        self.query.grab_focus()

    def hide_search(self):
        self.search_panel.set_visible(False)
        self.apply_search()
        self.update_actions()
        if self.current_doc and not self.current_doc.showing_preview:
            self.current_doc.editor.grab_focus()

    def apply_search(self):
        doc = self.current_doc
        if doc is None:
            return
        query = self.query.get_text() if self.search_panel.get_visible() else ""
        doc.search_settings.set_case_sensitive(self.case.get_active())
        doc.search_settings.set_search_text(query or None)
        for name in ("next-match", "previous-match"):
            self.lookup_action(name).set_enabled(bool(query))
        self.update_matches()

    def update_matches(self):
        if not self.current_doc or not self.search_panel.get_visible():
            return
        count = self.current_doc.search.get_occurrences_count()
        self.match_label.set_text("" if count < 0 else f"{count} {'match' if count == 1 else 'matches'}")

    def find(self, backwards):
        doc = self.current_doc
        if doc is None or not doc.search_settings.get_search_text():
            return False
        bounds = doc.buffer.get_selection_bounds()
        cursor = bounds[0 if backwards else 1] if bounds else doc.buffer.get_iter_at_mark(doc.buffer.get_insert())
        find = doc.search.backward if backwards else doc.search.forward
        matched, start, end, _wrapped = find(cursor)
        if matched:
            doc.buffer.select_range(start, end)
            doc.editor.scroll_to_iter(start, 0.1, False, 0, 0)
        return matched

    def replace_matches(self, replace_all):
        doc = self.current_doc
        if not doc or not doc.search_settings.get_search_text():
            return 0
        replacement = self.replacement.get_text()
        if replace_all:
            count = doc.search.replace_all(replacement, -1)
            self.message(f"Replaced {count} {'match' if count == 1 else 'matches'}.")
            return count
        bounds = doc.buffer.get_selection_bounds()
        success = bool(bounds and doc.search.replace(*bounds, replacement, -1))
        if not success:
            if not self.find(False):
                return 0
            success = doc.search.replace(*doc.buffer.get_selection_bounds(), replacement, -1)
        if success:
            self.find(False)
        return int(success)

    def toggle_preview(self):
        doc = self.current_doc
        doc.stack.set_visible_child_name("editor" if doc.showing_preview else "preview")
        if doc.showing_preview:
            self.hide_search()
            self.schedule_stats()
        else:
            doc.editor.grab_focus()
        self.update_actions()

    def update_cursor(self):
        doc = self.current_doc
        if doc:
            cursor = doc.buffer.get_iter_at_mark(doc.buffer.get_insert())
            self.cursor_label.set_text(f"Line {cursor.get_line() + 1}, Column {cursor.get_line_offset() + 1}")
        else:
            self.cursor_label.set_text("")

    def schedule_stats(self):
        doc = self.current_doc
        if doc and doc.words_revision == doc.revision:
            self.show_words(doc)
        else:
            self.words_label.set_text("")
        if not self.stats_timer:
            self.stats_timer = GLib.timeout_add(160, self.analyse_current)

    def show_words(self, doc):
        self.words_label.set_text(f"{doc.words:,} {'word' if doc.words == 1 else 'words'}")

    def analyse_current(self):
        self.stats_timer = 0
        doc = self.current_doc
        if doc is None:
            return GLib.SOURCE_REMOVE
        needs_words = doc.words_revision != doc.revision
        needs_preview = doc.showing_preview and doc.preview_revision != doc.revision
        if not (needs_words or needs_preview):
            return GLib.SOURCE_REMOVE
        if self.pending is not None:
            self.pending.cancel()
        text, revision = doc.text(), doc.revision

        def analyse():
            return (word_count(text) if needs_words else None, render(text) if needs_preview else None)

        def deliver(future):
            if self.closing or future is not self.pending or doc is not self.current_doc or revision != doc.revision:
                return GLib.SOURCE_REMOVE
            try:
                words, preview = future.result()
            except CancelledError:
                return GLib.SOURCE_REMOVE
            except Exception:
                self.message("Could not update the document preview.")
                return GLib.SOURCE_REMOVE
            if words is not None:
                doc.words, doc.words_revision = words, revision
                self.show_words(doc)
            if preview is not None:
                doc.paint_preview(preview)
                doc.preview_revision = revision
            return GLib.SOURCE_REMOVE

        self.pending = self.analysis.submit(analyse)
        self.pending.add_done_callback(lambda future: GLib.idle_add(deliver, future))
        return GLib.SOURCE_REMOVE

    def apply_source_preferences(self, doc):
        manager = GtkSource.StyleSchemeManager.get_default()
        scheme = manager.get_scheme("Adwaita-dark" if self.manager.get_dark() else "Adwaita")
        doc.buffer.set_style_scheme(scheme)
        doc.editor.set_show_line_numbers(read_config().get("notes_line_numbers", True))

    def apply_editor_preferences(self):
        prefs = read_config()
        font = Pango.FontDescription.from_string(prefs.get("notes_font", DEFAULT_FONT))
        family = (font.get_family() or "Monospace").replace("\\", "\\\\").replace('"', '\\"').replace("\n", " ")
        size = max(6, min(128, font.get_size() / Pango.SCALE or 12))
        style = {Pango.Style.ITALIC: "italic", Pango.Style.OBLIQUE: "oblique"}.get(font.get_style(), "normal")
        weight = max(100, min(900, round(int(font.get_weight()) / 100) * 100))
        css = f"""textview.alpha-notes-editor {{
            font-family: "{family}", "Noto Sans Sinhala", monospace;
            font-size: {size:g}pt;
            font-weight: {weight};
            font-style: {style};
        }}"""
        self.editor_css.load_from_data(css.encode())
        for doc in self.documents.values():
            self.apply_source_preferences(doc)

    def theme_changed(self, *_):
        self.style()
        self.apply_editor_preferences()

    def preferences(self):
        prefs = read_config()
        choices = ("DEFAULT", "FORCE_LIGHT", "FORCE_DARK")
        theme = Gtk.DropDown.new_from_strings(["System", "Light", "Dark"])
        configured = prefs.get("theme", "DEFAULT")
        theme.set_selected(choices.index(configured) if configured in choices else 0)
        theme.update_property([Gtk.AccessibleProperty.LABEL], ["Theme"])

        def set_theme(*_):
            save(theme=choices[theme.get_selected()])
            self.style()
            self.apply_editor_preferences()

        theme.connect("notify::selected", set_theme)
        font = Gtk.FontDialogButton(dialog=Gtk.FontDialog(title="Editor Font"),
                                    font_desc=Pango.FontDescription.from_string(prefs.get("notes_font", DEFAULT_FONT)))

        def set_font(*_):
            save(notes_font=font.get_font_desc().to_string())
            self.apply_editor_preferences()

        font.connect("notify::font-desc", set_font)
        line_numbers = Gtk.CheckButton(label="Show line numbers", active=prefs.get("notes_line_numbers", True))

        def show_numbers(*_):
            save(notes_line_numbers=line_numbers.get_active())
            self.apply_editor_preferences()

        line_numbers.connect("toggled", show_numbers)
        autosave = Gtk.CheckButton(label="Autosave named files", active=prefs.get("notes_autosave", True))
        autosave.connect("toggled", lambda *_: self.set_autosave(autosave.get_active()))
        body = box(box(label("Theme", hexpand=True), theme), box(label("Editor font", hexpand=True), font),
                   line_numbers, autosave, vertical=True, gap=12)
        dialog = Adw.MessageDialog(transient_for=self, modal=True, heading="Notes Preferences", extra_child=body)
        dialog.add_response("close", "Close")
        dialog.set_close_response("close")
        dialog.present()

    def set_autosave(self, enabled):
        self.autosave_enabled = enabled
        save(notes_autosave=enabled)
        for doc in self.documents.values():
            if doc.save_timer:
                GLib.source_remove(doc.save_timer)
                doc.save_timer = 0
            if enabled and doc.dirty and doc.path and not doc.problem:
                doc.save_timer = GLib.timeout_add(AUTOSAVE_DELAY_MS, self.autosave_due, doc)

    def close_page(self, view, page):
        doc = self.documents[page]
        if not doc.dirty:
            self.finish_page(doc, self.clear_draft(doc))
        else:
            dialog = self.close_dialog("Close Unsaved Note?", "Keep a recovery copy, save the note, or discard the edits.")
            dialog.add_response("save", "Save")
            dialog.connect("response", self.tab_response, doc)
            dialog.present()
        return Gdk.EVENT_STOP

    def close_dialog(self, title, detail):
        dialog = Adw.MessageDialog(transient_for=self, modal=True, heading=title, body=detail)
        dialog.add_response("cancel", "Cancel")
        dialog.add_response("keep", "Keep Draft")
        dialog.add_response("discard", "Discard")
        dialog.set_response_appearance("discard", Adw.ResponseAppearance.DESTRUCTIVE)
        dialog.set_default_response("cancel")
        dialog.set_close_response("cancel")
        return dialog

    def tab_response(self, _dialog, response, doc):
        if response == "save" and not doc.path:
            self.choose_destination(doc, lambda success: self.finish_page(doc, success))
            return
        confirmed = False
        if response == "save":
            confirmed = self.save_document(doc)
        elif response == "keep":
            confirmed = self.keep_draft(doc)
        elif response == "discard":
            confirmed = self.clear_draft(doc)
        self.finish_page(doc, confirmed)

    def finish_page(self, doc, close):
        if close:
            doc.cancel_timers()
            if self.current_doc is doc:
                self.current_doc = None
            self.documents.pop(doc.page)
        self.tab_view.close_page_finish(doc.page, close)
        if close and not self.documents:
            self.new_note()

    def close_requested(self, _window):
        if self.closing:
            return False
        if self.window_dialog or any(doc.dialog_open for doc in self.documents.values()):
            return True
        dirty = [doc for doc in self.documents.values() if doc.dirty]
        if not dirty:
            self.shutdown()
            return False
        dialog = self.close_dialog("Close Notes With Unsaved Edits?",
                                   "Keep recovery copies of these notes or cancel to continue editing.")
        dialog.set_response_label("keep", "Keep Drafts")
        dialog.set_response_label("discard", "Discard All")
        self.window_dialog = True

        def responded(_dialog, response):
            self.window_dialog = False
            if response in ("keep", "discard"):
                operate = self.keep_draft if response == "keep" else self.clear_draft
                if all(operate(doc) for doc in dirty):
                    self.shutdown()
                    self.destroy()

        dialog.connect("response", responded)
        dialog.present()
        return True

    def shutdown(self):
        self.closing = True
        for doc in self.documents.values():
            doc.cancel_timers()
            if not doc.dirty:
                self.clear_draft(doc)
        if self.stats_timer:
            GLib.source_remove(self.stats_timer)
            self.stats_timer = 0
        self.analysis.shutdown(wait=False, cancel_futures=True)
        self.manager.disconnect(self.theme_handler)
        Gtk.StyleContext.remove_provider_for_display(self.get_display(), self.editor_css)


def application(**options):
    app = Adw.Application(application_id=APP_ID, flags=Gio.ApplicationFlags.HANDLES_OPEN)

    def show(application, files=()):
        window = application.get_active_window()
        if not isinstance(window, NotesWindow):
            window = NotesWindow(application, **options)
            window.restore_drafts(inform=False)
        if files:
            window.open_files(files)
        if not window.documents:
            window.new_note()
        window.present()

    app.connect("activate", show)
    app.connect("open", lambda application, files, _count, _hint: show(application, files))
    return app


if __name__ == "__main__":
    raise SystemExit(application().run(sys.argv))
