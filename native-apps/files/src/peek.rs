use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, gdk_pixbuf::Pixbuf, gio, glib};

use crate::browser::tool;
use crate::operations::{archives, Item};
use crate::thumbnails::{scaled_raster, Pixels};

const TEXT_LIMIT: usize = 128 * 1024;
const DOCUMENT_LIMIT: u64 = 32 * 1024 * 1024;
const PREVIEW_SIDE: i32 = 1024;

struct Preview {
    metadata: String,
    content: Result<Content, String>,
}

enum Content {
    Image(Pixels),
    Pdf(Pixels),
    Text(String),
    Archive(String),
    Media { file: File, video: bool },
    Metadata,
}

fn inspect(item: &Item, cancel: &gio::Cancellable) -> Result<Preview, String> {
    item.check(cancel)?;
    let info = item
        .file
        .query_info(
            "standard::type,standard::content-type,standard::size,time::modified,unix::mode",
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            Some(cancel),
        )
        .map_err(|err| err.to_string())?;
    let kind = if info.has_attribute("standard::type") {
        info.file_type()
    } else {
        gio::FileType::Unknown
    };
    let mut details = vec![match kind {
        gio::FileType::Directory => "Folder".into(),
        gio::FileType::SymbolicLink => "Symbolic link".into(),
        _ => info.attribute_string("standard::content-type").map_or_else(
            || "File".into(),
            |mime| gio::content_type_get_description(&mime).to_string(),
        ),
    }];
    if kind == gio::FileType::Regular && info.has_attribute("standard::size") {
        details.push(glib::format_size(info.size().max(0) as u64).to_string());
    }
    if info.has_attribute("time::modified") {
        if let Some(time) = info
            .modification_date_time()
            .and_then(|time| time.to_local().ok())
        {
            if let Ok(formatted) = time.format("%x %X") {
                details.push(formatted.to_string());
            }
        }
    }
    if info.has_attribute("unix::mode") {
        details.push(format!(
            "Permissions {:03o}",
            info.attribute_uint32("unix::mode") & 0o777
        ));
    }
    let content = if kind == gio::FileType::Regular && item.file.path().is_some() {
        inspect_local(item, cancel)
    } else {
        Ok(Content::Metadata)
    };
    Ok(Preview {
        metadata: details.join(" · "),
        content,
    })
}

fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn inspect_local(item: &Item, cancel: &gio::Cancellable) -> Result<Content, String> {
    let error = |err: std::io::Error| err.to_string();
    let path = item.file.path().ok_or("Preview requires a local file.")?;
    let handle = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
        .open(path)
        .map_err(error)?;
    let metadata = handle.metadata().map_err(error)?;
    if !metadata.is_file() {
        return Ok(Content::Metadata);
    }
    let anchored = fd_path(&handle);
    if let Some(identity) = &item.identity {
        let opened = gio::File::for_path(&anchored)
            .query_info("id::file", gio::FileQueryInfoFlags::NONE, Some(cancel))
            .map_err(|err| err.to_string())?;
        if opened.attribute_string("id::file").as_deref() != Some(identity) {
            return Err("The selected file changed. Select it again to preview it.".into());
        }
    }
    let mut file = File::open(anchored).map_err(error)?;
    let mut sample = Vec::new();
    (&mut file)
        .take(TEXT_LIMIT as u64)
        .read_to_end(&mut sample)
        .map_err(error)?;
    let magic = &sample[..sample.len().min(4096)];
    let (format, _) = gio::content_type_guess(None::<&std::path::Path>, magic);
    let format = format.as_str();
    cancel
        .set_error_if_cancelled()
        .map_err(|err| err.to_string())?;
    file.seek(SeekFrom::Start(0)).map_err(error)?;
    match format {
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp" | "image/tiff" => {
            check_size(metadata.len())?;
            scaled_raster(&fd_path(&file), PREVIEW_SIDE)
                .map(Content::Image)
                .ok_or_else(|| "The image is damaged or exceeds the preview dimensions.".into())
        }
        "application/pdf" => {
            check_size(metadata.len())?;
            render_pdf(file, cancel).map(Content::Pdf)
        }
        "application/zip"
        | "application/x-tar"
        | "application/gzip"
        | "application/x-gzip"
        | "application/x-bzip"
        | "application/x-bzip2"
        | "application/x-xz"
        | "application/zstd" => {
            check_size(metadata.len())?;
            archives::contents(&file, cancel).map(Content::Archive)
        }
        "audio/x-wav" | "audio/vnd.wave" | "audio/mpeg" | "audio/flac" | "audio/x-flac"
        | "audio/ogg" | "audio/webm" | "audio/mp4" => Ok(Content::Media { file, video: false }),
        "video/mp4" | "video/webm" | "video/ogg" | "video/x-matroska" | "video/quicktime"
        | "video/x-msvideo" => Ok(Content::Media { file, video: true }),
        "application/ogg" => Ok(Content::Media {
            video: magic.windows(7).any(|bytes| bytes == b"\x80theora"),
            file,
        }),
        _ => Ok(text(&sample, format, metadata.len() > sample.len() as u64)
            .map_or(Content::Metadata, Content::Text)),
    }
}

fn text(sample: &[u8], format: &str, truncated: bool) -> Option<String> {
    let mut text = if sample.starts_with(b"\xff\xfe") || sample.starts_with(b"\xfe\xff") {
        let little_endian = sample[0] == 0xff;
        let units: Vec<_> = sample[2..]
            .chunks_exact(2)
            .map(|pair| {
                let bytes = [pair[0], pair[1]];
                if little_endian {
                    u16::from_le_bytes(bytes)
                } else {
                    u16::from_be_bytes(bytes)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    } else if !sample.contains(&0) && gio::content_type_is_a(format, "text/plain") {
        String::from_utf8_lossy(sample.strip_prefix(b"\xef\xbb\xbf").unwrap_or(sample)).into_owned()
    } else if sample.is_empty() {
        String::new()
    } else {
        return None;
    };
    if text.contains('\0') {
        text = text.replace('\0', "�");
    }
    if truncated {
        text.push_str("\n\nPreview limited to the first 128 KiB.");
    }
    Some(text)
}

fn check_size(size: u64) -> Result<(), String> {
    if size <= DOCUMENT_LIMIT {
        Ok(())
    } else {
        Err("This file exceeds the 32 MiB preview limit.".into())
    }
}

fn render_pdf(file: File, cancel: &gio::Cancellable) -> Result<Pixels, String> {
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    );
    launcher.take_stdin_fd(file);
    let args = [
        "/usr/bin/pdftoppm",
        "-f",
        "1",
        "-l",
        "1",
        "-singlefile",
        "-scale-to",
        "1024",
        "-",
    ];
    let command = args.map(OsStr::new);
    let process = launcher
        .spawn(&command)
        .map_err(|_| "Install Poppler utilities to preview PDF files.")?;
    let result = process.communicate(None, Some(cancel));
    if result.is_err() {
        process.force_exit();
    }
    let (output, _) = result.map_err(|err| err.to_string())?;
    let output = output
        .filter(|bytes| process.is_successful() && bytes.len() <= 4 * 1024 * 1024)
        .ok_or("The first PDF page could not be rendered.")?;
    let stream = gio::MemoryInputStream::from_bytes(&output);
    Pixbuf::from_stream(&stream, Some(cancel))
        .map(|image| Pixels::from_pixbuf(&image))
        .map_err(|err| err.to_string())
}

struct Peek {
    items: Vec<Item>,
    position: Cell<usize>,
    name: gtk::Label,
    status: gtk::Label,
    body: gtk::Box,
    previous: gtk::Button,
    next: gtk::Button,
    pending: RefCell<Option<gio::Cancellable>>,
    timer: RefCell<Option<glib::SourceId>>,
    media: RefCell<Option<(gtk::MediaFile, File)>>,
}

pub fn show(parent: &adw::ApplicationWindow, items: Vec<Item>) {
    if items.is_empty() {
        return;
    }
    let window = adw::Window::builder()
        .title("ALPHA Peek")
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .default_width(670)
        .default_height(510)
        .build();
    window.set_widget_name("files-peek");
    let header = adw::HeaderBar::new();
    let previous = tool(
        "go-previous-symbolic",
        "Previous selected file",
        "files-peek-previous",
    );
    let next = tool("go-next-symbolic", "Next selected file", "files-peek-next");
    if items.len() > 1 {
        header.pack_start(&previous);
        header.pack_start(&next);
    }
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
    panel.append(&header);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.add_css_class("files-quick-panel");
    let name = gtk::Label::builder()
        .xalign(0.0)
        .selectable(true)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .build();
    name.add_css_class("title-3");
    name.set_widget_name("files-peek-name");
    let status = gtk::Label::builder().xalign(0.0).wrap(true).build();
    status.set_widget_name("files-peek-metadata");
    status.add_css_class("dim-label");
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.set_vexpand(true);
    content.append(&name);
    content.append(&status);
    content.append(&body);
    panel.append(&content);
    window.set_content(Some(&panel));

    let peek = Rc::new(Peek {
        items,
        position: Cell::new(0),
        name,
        status,
        body,
        previous,
        next,
        pending: RefCell::new(None),
        timer: RefCell::new(None),
        media: RefCell::new(None),
    });
    for (button, delta) in [(&peek.previous, -1), (&peek.next, 1)] {
        let weak = Rc::downgrade(&peek);
        button.connect_clicked(move |_| {
            if let Some(peek) = weak.upgrade() {
                let position = peek.position.get().saturating_add_signed(delta);
                peek.position.set(position.min(peek.items.len() - 1));
                peek.load();
            }
        });
    }
    let keys = gtk::EventControllerKey::new();
    let weak = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
    let pinned = Rc::clone(&peek);
    window.connect_close_request(move |_| {
        pinned.clear();
        glib::Propagation::Proceed
    });
    let pinned = Rc::clone(&peek);
    window.connect_destroy(move |_| pinned.clear());
    peek.load();
    window.present();
}

impl Peek {
    fn clear(&self) {
        if let Some(cancel) = self.pending.take() {
            cancel.cancel();
        }
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        if let Some((stream, _file)) = self.media.take() {
            stream.pause();
            stream.clear();
        }
        while let Some(child) = self.body.first_child() {
            self.body.remove(&child);
        }
    }

    fn load(self: &Rc<Self>) {
        self.clear();
        let index = self.position.get();
        let item = self.items[index].clone();
        self.previous.set_sensitive(index > 0);
        self.next.set_sensitive(index + 1 < self.items.len());
        self.name
            .set_label(&crate::locations::folder_label(&item.file));
        self.name.set_tooltip_text(Some(&item.file.parse_name()));
        self.status.set_label("Loading preview…");
        let cancel = gio::Cancellable::new();
        self.pending.replace(Some(cancel.clone()));
        let weak = Rc::downgrade(self);
        self.timer.replace(Some(glib::timeout_add_local_once(
            Duration::from_secs(8),
            move || {
                if let Some(peek) = weak.upgrade() {
                    peek.timer.take();
                    if let Some(cancel) = peek.pending.take() {
                        cancel.cancel();
                    }
                    peek.status.set_label("Preview timed out.");
                }
            },
        )));
        let worker_cancel = cancel.clone();
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let result = gio::spawn_blocking(move || inspect(&item, &worker_cancel)).await;
            let Some(peek) = weak.upgrade().filter(|_| !cancel.is_cancelled()) else {
                return;
            };
            peek.pending.take();
            if let Some(timer) = peek.timer.take() {
                timer.remove();
            }
            match result {
                Ok(Ok(preview)) => {
                    peek.status.set_label(&preview.metadata);
                    peek.display(preview.content);
                }
                Ok(Err(error)) => peek.status.set_label(&error),
                Err(_) => peek.status.set_label("The preview could not be loaded."),
            }
        });
    }

    fn display(&self, content: Result<Content, String>) {
        match content {
            Ok(Content::Image(pixels)) => self.picture(pixels, "files-peek-image"),
            Ok(Content::Pdf(pixels)) => {
                self.body.append(&gtk::Label::new(Some("First page")));
                self.picture(pixels, "files-peek-pdf");
            }
            Ok(Content::Text(text)) => self.text(&text, "files-peek-text"),
            Ok(Content::Archive(entries)) => self.text(&entries, "files-peek-archive"),
            Ok(Content::Media { file, video }) => {
                let stream = gtk::MediaFile::for_file(&gio::File::for_path(fd_path(&file)));
                if video {
                    let view = gtk::Video::for_media_stream(Some(&stream));
                    view.set_widget_name("files-peek-video");
                    view.set_vexpand(true);
                    view.set_autoplay(false);
                    self.body.append(&view);
                } else {
                    let controls = gtk::MediaControls::new(Some(&stream));
                    controls.set_widget_name("files-peek-audio");
                    self.body.append(&controls);
                }
                let status = gtk::Label::new(None);
                status.set_wrap(true);
                status.set_visible(false);
                self.body.append(&status);
                let update = move |media: &gtk::MediaFile| {
                    if let Some(error) = media.error() {
                        status.set_label(&error.to_string());
                        status.set_visible(true);
                    }
                };
                update(&stream);
                stream.connect_error_notify(update);
                self.media.replace(Some((stream, file)));
            }
            Ok(Content::Metadata) => {
                let label = gtk::Label::new(Some("File information only"));
                label.set_widget_name("files-peek-information");
                self.body.append(&label);
            }
            Err(error) => {
                let label = gtk::Label::new(Some(&error));
                label.set_widget_name("files-peek-error");
                label.set_wrap(true);
                self.body.append(&label);
            }
        }
    }

    fn picture(&self, pixels: Pixels, name: &str) {
        let picture = gtk::Picture::for_paintable(&pixels.texture());
        picture.set_widget_name(name);
        picture.set_vexpand(true);
        picture.set_content_fit(gtk::ContentFit::Contain);
        self.body.append(&picture);
    }

    fn text(&self, text: &str, name: &str) {
        let view = gtk::TextView::builder()
            .editable(false)
            .monospace(true)
            .wrap_mode(gtk::WrapMode::WordChar)
            .build();
        view.set_widget_name(name);
        view.buffer().set_text(text);
        self.body.append(
            &gtk::ScrolledWindow::builder()
                .vexpand(true)
                .child(&view)
                .build(),
        );
    }
}
