"""Flatpak repository, AppStream and transaction support for ALPHA Store."""
from dataclasses import dataclass
import gzip
from pathlib import Path
import subprocess
from urllib.parse import urljoin
import xml.etree.ElementTree as ET

import gi

gi.require_version("Flatpak", "1.0")
from gi.repository import Flatpak, Gio, GLib

FLATHUB = "https://dl.flathub.org/repo/flathub.flatpakrepo"
XML_LANG = "{http://www.w3.org/XML/1998/namespace}lang"


@dataclass(frozen=True)
class Application:
    scope: str
    remote: str
    ref: str
    name: str
    summary: str
    description: str
    categories: tuple
    screenshots: tuple
    icon: Path | None = None

    @property
    def app_id(self):
        return self.ref.split("/")[1]


@dataclass(frozen=True)
class Installed:
    scope: str
    remote: str
    ref: str
    name: str
    version: str
    size: int

    @property
    def is_app(self):
        return self.ref.startswith("app/")


def translated(element, tag, languages):
    matches = {node.get(XML_LANG, "C"): node for node in element.findall(tag)}
    return next((matches[lang] for lang in languages if lang in matches), matches.get("C"))


def description_text(node):
    if node is None:
        return ""
    blocks = []
    for child in node:
        if child.tag in ("ol", "ul"):
            blocks.append("\n".join("• " + " ".join("".join(item.itertext()).split())
                                    for item in child.findall("li")))
        else:
            blocks.append(" ".join("".join(child.itertext()).split()))
    return "\n\n".join(filter(None, blocks)) or " ".join("".join(node.itertext()).split())


def screenshot_urls(node, media_base):
    urls = []
    screenshots = sorted(node.findall("screenshots/screenshot"), key=lambda shot: shot.get("type") != "default")
    for screenshot in screenshots:
        images = [(image, urljoin(media_base, (image.text or "").strip()))
                  for image in screenshot.findall("image") if (image.text or "").strip()]
        images = [(image, url) for image, url in images if url.startswith("https://")]
        if images:
            # Prefer a published thumbnail close to the width of the details panel.
            def distance(candidate):
                image, _ = candidate
                value = image.get("width", "")
                return abs(int(value) - 720) if value.isdecimal() and len(value) < 7 else 10000

            urls.append(min(images, key=distance)[1])
    return tuple(dict.fromkeys(urls))


def cached_icon(node, directory):
    for width in ("64", "128"):
        icon = node.find(f"icon[@type='cached'][@width='{width}']")
        if icon is not None and icon.text and Path(icon.text).name == icon.text:
            for folder in (directory / "icons", directory / "icons" / "flatpak"):
                path = folder / f"{width}x{width}" / icon.text
                if path.is_file():
                    return path
    return None


def read_catalog(path, scope, remote, arch):
    languages = [language.replace("_", "-").split(".")[0] for language in GLib.get_language_names()]
    opener = gzip.open if path.suffix == ".gz" else Path.open
    with opener(path, "rb") as source:
        stream = ET.iterparse(source, events=("start", "end"))
        _, root = next(stream)
        media_base = root.get("media_baseurl", "")
        if media_base:
            media_base = media_base.rstrip("/") + "/"
        for event, node in stream:
            if event != "end" or node.tag != "component":
                continue
            for bundle in node.findall("bundle"):
                ref = (bundle.text or "").split("/")
                if bundle.get("type") != "flatpak" or len(ref) != 4 or ref[0] != "app" or ref[2] != arch:
                    continue
                name = translated(node, "name", languages)
                summary = translated(node, "summary", languages)
                yield Application(
                    scope, remote, bundle.text, name.text if name is not None and name.text else ref[1],
                    summary.text if summary is not None and summary.text else "",
                    description_text(translated(node, "description", languages)),
                    tuple(tag.text for tag in node.findall("categories/category") if tag.text),
                    screenshot_urls(node, media_base),
                    cached_icon(node, path.parent),
                )
            root.remove(node)


class FlatpakStore:
    def installations(self):
        yield "user", Flatpak.Installation.new_user()
        try:
            installation = Flatpak.Installation.new_system()
        except GLib.Error as error:
            if not error.matches(Gio.io_error_quark(), Gio.IOErrorEnum.NOT_FOUND):
                raise
        else:
            yield "system", installation

    def installation(self, scope):
        return Flatpak.Installation.new_user() if scope == "user" else Flatpak.Installation.new_system()

    def catalog(self, refresh=False, cancellable=None):
        apps = {}
        errors = []
        remotes = []
        arch = Flatpak.get_default_arch()
        for scope, installation in self.installations():
            try:
                sources = installation.list_remotes(cancellable)
            except GLib.Error as error:
                errors.append(f"{scope}: {error.message}")
                continue
            for source in sources:
                if source.get_disabled() or source.get_noenumerate():
                    continue
                name = source.get_name()
                remotes.append((scope, name))
                directory = Path(source.get_appstream_dir(arch).get_path())
                candidates = directory / "appstream.xml", directory / "appstream.xml.gz"
                if refresh or not any(path.is_file() for path in candidates):
                    try:
                        installation.update_appstream_sync(name, arch, None, cancellable)
                    except GLib.Error as error:
                        if cancellable and cancellable.is_cancelled():
                            raise
                        errors.append(f"{name}: {error.message}")
                path = next((path for path in candidates if path.is_file()), None)
                if path is None:
                    continue
                try:
                    for app in read_catalog(path, scope, name, arch):
                        apps[scope, name, app.ref] = app
                except (ET.ParseError, OSError, EOFError) as error:
                    errors.append(f"{name}: {error}")
        return tuple(apps.values()), tuple(remotes), errors

    def installed(self, updates=False, cancellable=None):
        found = []
        errors = []
        for scope, installation in self.installations():
            try:
                refs = (installation.list_installed_refs_for_update(cancellable) if updates
                        else installation.list_installed_refs(cancellable))
            except GLib.Error as error:
                errors.append(f"{scope}: {error.message}")
                continue
            for ref in refs:
                found.append(Installed(scope, ref.get_origin() or "", ref.format_ref(),
                                       ref.get_appdata_name() or ref.get_name(),
                                       ref.get_appdata_version() or ref.get_branch(), ref.get_installed_size()))
        return sorted(found, key=lambda item: item.name.casefold()), errors

    def download_size(self, app, cancellable=None):
        installation = self.installation(app.scope)
        ok, size, _ = installation.fetch_remote_size_sync(app.remote, Flatpak.Ref.parse(app.ref), cancellable)
        return size if ok else None

    def transact(self, scope, action, items, cancellable, report):
        installation = self.installation(scope)
        transaction = Flatpak.Transaction.new_for_installation(installation, cancellable)
        transaction.add_default_dependency_sources()
        # Use the configured remotes and the system authentication agent.
        # Any repository addition must be explicitly reviewed in Store or Fusion.
        transaction.connect("add-new-remote", lambda *_: False)
        for item in items:
            if action == "install":
                transaction.add_install(item.remote, item.ref, None)
            elif action == "update":
                transaction.add_update(item.ref, None, None)
            else:
                transaction.add_uninstall(item.ref)

        started = 0
        total = 1

        def ready(_tx):
            nonlocal total
            total = max(1, len(transaction.get_operations()))
            return True

        def operation_started(_tx, operation, progress):
            nonlocal started
            offset = started
            started += 1
            progress.set_update_frequency(200)

            def changed(current):
                value = None if current.get_is_estimating() else (offset + current.get_progress() / 100) / total
                report(value, current.get_status() or operation.get_ref())

            progress.connect("changed", changed)
            changed(progress)

        transaction.connect("ready", ready)
        transaction.connect("new-operation", operation_started)
        if not transaction.run(cancellable):
            raise RuntimeError("Flatpak did not complete the transaction.")

    def prune(self, cancellable, report):
        refs = self.installation("user").list_unused_refs(None, cancellable)
        items = [Installed("user", "", ref.format_ref(), ref.get_name(), "", 0)
                 for ref in refs if ref.get_kind() == Flatpak.RefKind.RUNTIME]
        if items:
            self.transact("user", "remove", items, cancellable, report)

    def launch(self, item):
        _, name, arch, branch = item.ref.split("/")
        self.installation(item.scope).launch(name, arch, branch, None, None)

    def add_flathub(self, cancellable, report):
        # The official .flatpakrepo descriptor supplies Flathub's signing key.
        report(None, "Adding the signed Flathub repository…")
        result = subprocess.run(["flatpak", "remote-add", "--user", "--if-not-exists",
                                 "flathub", FLATHUB], capture_output=True, text=True, timeout=90)
        if result.returncode:
            raise RuntimeError(result.stderr.strip() or "Could not add Flathub.")
