use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gdk_pixbuf::Pixbuf, gio, glib};

const SIDE: i32 = 128;
const CACHE: usize = 64;
const PENDING: usize = 128;
const WORKERS: u8 = 2;

#[derive(Clone, PartialEq, Eq)]
pub struct Key {
    path: PathBuf,
    size: u64,
    modified: (u64, u32),
}

impl Key {
    pub fn from_file(file: &gio::File, size: Option<u64>, modified: (u64, u32)) -> Option<Self> {
        let size = size.filter(|size| *size <= 32 * 1024 * 1024)?;
        let path = file.path()?;
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        matches!(
            extension.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tiff" | "tif"
        )
        .then_some(Self {
            path,
            size,
            modified,
        })
    }
}

struct Request {
    key: Key,
    row: glib::WeakRef<gtk::ListItem>,
    entry: glib::WeakRef<glib::Object>,
    image: glib::WeakRef<gtk::Image>,
}

impl Request {
    fn image(&self) -> Option<gtk::Image> {
        let row = self.row.upgrade()?;
        let entry = self.entry.upgrade()?;
        let image = self.image.upgrade()?;
        (row.item().as_ref() == Some(&entry) && image.is_mapped()).then_some(image)
    }
}

#[derive(Default)]
pub struct Thumbnails {
    cache: RefCell<VecDeque<(Key, Option<gdk::Texture>)>>,
    pending: RefCell<VecDeque<Request>>,
    active: Cell<u8>,
}

impl Thumbnails {
    pub fn request(
        self: &Rc<Self>,
        key: Key,
        row: &gtk::ListItem,
        entry: &glib::Object,
        image: &gtk::Image,
    ) {
        if !image.is_mapped() {
            return;
        }
        if let Some(cached) = self.get(&key) {
            if let Some(texture) = cached {
                image.set_paintable(Some(&texture));
            }
            return;
        }
        let mut queue = self.pending.borrow_mut();
        queue.retain(|item| item.image().is_some_and(|pending| pending != *image));
        if queue.len() == PENDING {
            queue.pop_front();
        }
        queue.push_back(Request {
            key,
            row: row.downgrade(),
            entry: entry.downgrade(),
            image: image.downgrade(),
        });
        drop(queue);
        self.pump();
    }

    fn get(&self, key: &Key) -> Option<Option<gdk::Texture>> {
        let mut cache = self.cache.borrow_mut();
        let index = cache.iter().position(|(candidate, _)| candidate == key)?;
        let item = cache.remove(index).unwrap();
        let texture = item.1.clone();
        cache.push_back(item);
        Some(texture)
    }

    fn pump(self: &Rc<Self>) {
        while self.active.get() < WORKERS {
            let Some(request) = self.pending.borrow_mut().pop_front() else {
                break;
            };
            let Some(image) = request.image() else {
                continue;
            };
            if let Some(cached) = self.get(&request.key) {
                if let Some(texture) = cached {
                    image.set_paintable(Some(&texture));
                }
                continue;
            }
            self.active.set(self.active.get() + 1);
            let key = request.key.clone();
            let weak = Rc::downgrade(self);
            glib::MainContext::default().spawn_local(async move {
                let pixels = gio::spawn_blocking(move || decode(&key))
                    .await
                    .ok()
                    .flatten();
                let Some(cache) = weak.upgrade() else { return };
                cache.active.set(cache.active.get() - 1);
                let texture = pixels.map(Pixels::texture);
                if let (Some(image), Some(texture)) = (request.image(), texture.as_ref()) {
                    image.set_paintable(Some(texture));
                }
                let mut entries = cache.cache.borrow_mut();
                entries.retain(|(candidate, _)| *candidate != request.key);
                if entries.len() == CACHE {
                    entries.pop_front();
                }
                entries.push_back((request.key, texture));
                drop(entries);
                cache.pump();
            });
        }
    }
}

pub struct Pixels {
    width: i32,
    height: i32,
    stride: usize,
    alpha: bool,
    bytes: Vec<u8>,
}

impl Pixels {
    pub fn from_pixbuf(image: &Pixbuf) -> Self {
        let stride = image.rowstride() as usize;
        let mut bytes = image.read_pixel_bytes().to_vec();
        bytes.resize(stride * image.height() as usize, 0);
        Self {
            width: image.width(),
            height: image.height(),
            stride,
            alpha: image.has_alpha(),
            bytes,
        }
    }

    pub fn texture(self) -> gdk::Texture {
        let format = if self.alpha {
            gdk::MemoryFormat::R8g8b8a8
        } else {
            gdk::MemoryFormat::R8g8b8
        };
        gdk::MemoryTexture::new(
            self.width,
            self.height,
            format,
            &glib::Bytes::from_owned(self.bytes),
            self.stride,
        )
        .upcast()
    }
}

pub fn scaled_raster(path: &std::path::Path, side: i32) -> Option<Pixels> {
    let (_, width, height) = Pixbuf::file_info(path)?;
    if width <= 0 || height <= 0 || i64::from(width) * i64::from(height) > 16_000_000 {
        return None;
    }
    Pixbuf::from_file_at_scale(path, side, side, true)
        .ok()
        .map(|image| Pixels::from_pixbuf(&image))
}

fn decode(key: &Key) -> Option<Pixels> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&key.path)
        .ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file()
        || metadata.len() != key.size
        || (
            metadata.mtime() as u64,
            (metadata.mtime_nsec() / 1000) as u32,
        ) != key.modified
    {
        return None;
    }
    let path = std::path::PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    let pixels = scaled_raster(&path, SIDE)?;
    let current = file.metadata().ok()?;
    if (metadata.ctime(), metadata.ctime_nsec()) != (current.ctime(), current.ctime_nsec()) {
        return None;
    }
    Some(pixels)
}
