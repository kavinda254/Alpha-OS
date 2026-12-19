use std::ffi::CStr;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::{operations::Item, scans::Snapshot};

const LIFETIME: Duration = Duration::from_secs(5 * 60);
const POLL: Duration = Duration::from_millis(100);
const REQUEST_LIMIT: Duration = Duration::from_secs(3);

#[derive(Clone)]
struct Interface {
    name: String,
    address: Ipv4Addr,
    mask: Ipv4Addr,
}

impl Interface {
    fn permits(&self, peer: SocketAddr) -> bool {
        let SocketAddr::V4(peer) = peer else {
            return false;
        };
        let mask = u32::from(self.mask);
        u32::from(*peer.ip()) & mask == u32::from(self.address) & mask
    }
}

fn interfaces() -> io::Result<Vec<Interface>> {
    struct Addresses(*mut libc::ifaddrs);
    impl Drop for Addresses {
        fn drop(&mut self) {
            unsafe { libc::freeifaddrs(self.0) };
        }
    }
    let mut list = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let addresses = Addresses(list);
    let mut next = addresses.0;
    let mut result = Vec::new();
    while let Some(entry) = unsafe { next.as_ref() } {
        next = entry.ifa_next;
        if entry.ifa_flags & libc::IFF_UP as u32 == 0 || entry.ifa_netmask.is_null() {
            continue;
        }
        let Some(address) = (unsafe { entry.ifa_addr.as_ref() }) else {
            continue;
        };
        if i32::from(address.sa_family) != libc::AF_INET {
            continue;
        }
        // getifaddrs supplies sockaddr_in values for both an IPv4 address and its mask.
        let ipv4 = |addr: *const libc::sockaddr| {
            Ipv4Addr::from(
                unsafe { (*addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr }.to_ne_bytes(),
            )
        };
        let address = ipv4(entry.ifa_addr);
        let mask = ipv4(entry.ifa_netmask);
        if (address.is_private() || address.is_link_local()) && !mask.is_unspecified() {
            result.push(Interface {
                name: unsafe { CStr::from_ptr(entry.ifa_name) }
                    .to_string_lossy()
                    .into_owned(),
                address,
                mask,
            });
        }
    }
    result.sort_unstable_by(|a, b| a.name.cmp(&b.name).then_with(|| a.address.cmp(&b.address)));
    result.dedup_by_key(|entry| entry.address);
    Ok(result)
}

struct Share {
    listener: TcpListener,
    interface: Interface,
    file: File,
    stamp: Snapshot,
    route: String,
    url: String,
    disposition: String,
}

impl Share {
    fn bind(interface: Interface, path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let stat = file.metadata()?;
        if !stat.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Choose a regular file.",
            ));
        }
        let stamp = Snapshot::from_metadata(&stat);
        let mut secret = [0; 24];
        File::open("/dev/urandom")?.read_exact(&mut secret)?;
        let mut route = String::from("/");
        for byte in secret {
            use std::fmt::Write as _;
            write!(route, "{byte:02x}").unwrap();
        }
        let listener = TcpListener::bind((interface.address, 0))?;
        listener.set_nonblocking(true)?;
        let url = format!("http://{}{route}", listener.local_addr()?);
        let filename = path.file_name().unwrap_or_default().to_string_lossy();
        let encoded = glib::uri_escape_string(filename.as_ref(), None::<&str>, false);
        let disposition = format!("attachment; filename=\"download\"; filename*=UTF-8''{encoded}");
        Ok(Self {
            listener,
            interface,
            file,
            stamp,
            route,
            url,
            disposition,
        })
    }

    fn run(mut self, deadline: Instant, stop: &gio::Cancellable) {
        let mut buffer = [0; 64 * 1024];
        while active(deadline, stop) {
            match self.listener.accept() {
                Ok((mut stream, peer)) if self.interface.permits(peer) => {
                    let _ = self.send(&mut stream, deadline, stop, &mut buffer);
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(POLL),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return,
            }
        }
    }

    fn send(
        &mut self,
        stream: &mut TcpStream,
        deadline: Instant,
        stop: &gio::Cancellable,
        buffer: &mut [u8],
    ) -> io::Result<()> {
        stream.set_read_timeout(Some(POLL))?;
        stream.set_write_timeout(Some(POLL))?;
        let request_deadline = deadline.min(Instant::now() + REQUEST_LIMIT);
        let mut headers = [0; 4096];
        let mut length = 0;
        while active(request_deadline, stop) && length < headers.len() {
            match stream.read(&mut headers[length..]) {
                Ok(0) => return Ok(()),
                Ok(count) => length += count,
                Err(error) if transient(&error) => continue,
                Err(error) => return Err(error),
            }
            if headers[..length].windows(4).any(|part| part == b"\r\n\r\n") {
                break;
            }
        }
        if !active(request_deadline, stop)
            || !headers[..length].windows(4).any(|part| part == b"\r\n\r\n")
        {
            return Ok(());
        }
        let request = headers[..length]
            .split(|byte| *byte == b'\r')
            .next()
            .unwrap_or_default();
        let expected = format!("GET {} HTTP/1.", self.route);
        let authorized = request
            .strip_prefix(expected.as_bytes())
            .is_some_and(|version| version == b"1" || version == b"0");
        if !authorized {
            return write_until(stream, b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\nCache-Control: no-store\r\n\r\n", deadline, stop);
        }
        if !self.stamp.matches(&self.file.metadata()?) {
            return write_until(stream, b"HTTP/1.1 410 Gone\r\nConnection: close\r\nContent-Length: 0\r\nCache-Control: no-store\r\n\r\n", deadline, stop);
        }
        self.file.rewind()?;
        let response = format!(
            "HTTP/1.1 200 OK\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Type: application/octet-stream\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Disposition: {}\r\nContent-Length: {}\r\n\r\n",
            self.disposition, self.stamp.len
        );
        write_until(stream, response.as_bytes(), deadline, stop)?;
        let mut remaining = self.stamp.len;
        while remaining > 0 && active(deadline, stop) && self.stamp.matches(&self.file.metadata()?)
        {
            let limit = remaining.min(buffer.len() as u64) as usize;
            let length = self.file.read(&mut buffer[..limit])?;
            if length == 0 || !self.stamp.matches(&self.file.metadata()?) {
                break;
            }
            write_until(stream, &buffer[..length], deadline, stop)?;
            remaining -= length as u64;
        }
        Ok(())
    }
}

fn transient(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

fn active(deadline: Instant, stop: &gio::Cancellable) -> bool {
    !stop.is_cancelled() && Instant::now() < deadline
}

fn write_until(
    stream: &mut TcpStream,
    mut data: &[u8],
    deadline: Instant,
    stop: &gio::Cancellable,
) -> io::Result<()> {
    let mut idle_until = Instant::now() + REQUEST_LIMIT;
    while !data.is_empty() {
        if !active(deadline.min(idle_until), stop) {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Share ended or connection stalled.",
            ));
        }
        match stream.write(data) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(count) => {
                data = &data[count..];
                idle_until = Instant::now() + REQUEST_LIMIT;
            }
            Err(error) if transient(&error) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn qr_png(url: &str) -> Result<Vec<u8>, String> {
    let mut encoder = Command::new("qrencode")
        .args(["-o", "-", "-s", "5", "-m", "4", "-l", "M"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("Could not start qrencode. {error}"))?;
    let written = encoder.stdin.take().unwrap().write_all(url.as_bytes());
    let output = encoder
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if written.is_err() || !output.status.success() {
        return Err("Could not generate a QR code.".into());
    }
    Ok(output.stdout)
}

pub fn open(parent: &adw::ApplicationWindow, item: Item) {
    let Some(path) = item.file.path() else { return };
    let choices = interfaces();
    let dialog = adw::MessageDialog::new(Some(parent), Some("Quick Share"),
        Some(&format!("Share {} using an unencrypted link on a trusted local network. The link expires after 5 minutes or when you close this window.",
            path.file_name().unwrap_or_default().to_string_lossy())));
    dialog.set_modal(true);
    dialog.set_destroy_with_parent(true);
    dialog.set_widget_name("files-quick-share");
    dialog.add_response("close", "Close");
    dialog.set_close_response("close");
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let status = gtk::Label::builder().wrap(true).build();
    status.set_widget_name("files-share-status");
    dialog.set_extra_child(Some(&body));
    let interfaces = match choices {
        Ok(interfaces) if !interfaces.is_empty() => interfaces,
        _ => {
            status.set_label("No private IPv4 network interface is available.");
            body.append(&status);
            dialog.present();
            return;
        }
    };
    let names: Vec<_> = interfaces
        .iter()
        .map(|entry| format!("{} · {}", entry.name, entry.address))
        .collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let selector = gtk::DropDown::from_strings(&names);
    selector.set_widget_name("files-share-network");
    if interfaces.len() > 1 {
        selector.set_selected(gtk::INVALID_LIST_POSITION);
    }
    let network_label = gtk::Label::with_mnemonic("_Network interface");
    network_label.set_xalign(0.0);
    network_label.set_mnemonic_widget(Some(&selector));
    body.append(&network_label);
    body.append(&selector);
    let start = alpha_design::button("Start Sharing", true);
    start.set_widget_name("files-share-start");
    start.set_sensitive(selector.selected() != gtk::INVALID_LIST_POSITION);
    let start_button = start.downgrade();
    selector.connect_selected_notify(move |selector| {
        if let Some(start) = start_button.upgrade() {
            start.set_sensitive(selector.selected() != gtk::INVALID_LIST_POSITION);
        }
    });
    body.append(&start);
    body.append(&status);
    let qr = gtk::Picture::builder()
        .width_request(200)
        .height_request(200)
        .visible(false)
        .build();
    qr.set_widget_name("files-share-qr");
    qr.set_alternative_text(Some("QR code for the temporary download link"));
    body.append(&qr);
    let link = gtk::Entry::builder().editable(false).visible(false).build();
    link.set_widget_name("files-share-link");
    link.update_property(&[gtk::accessible::Property::Label("Temporary download link")]);
    body.append(&link);
    let copy = gtk::Button::with_label("Copy Link");
    copy.set_visible(false);
    body.append(&copy);
    let link_ref = link.downgrade();
    copy.connect_clicked(move |button| {
        if let Some(link) = link_ref.upgrade() {
            button.clipboard().set_text(&link.text());
        }
    });

    let stop = gio::Cancellable::new();
    let stop_on_close = stop.clone();
    dialog.connect_response(None, move |_, _| stop_on_close.cancel());
    let stop_on_destroy = stop.clone();
    dialog.connect_destroy(move |_| stop_on_destroy.cancel());
    let weak = dialog.downgrade();
    let owner = start.downgrade();
    start.connect_clicked(move |start| {
        let Some(interface) = interfaces.get(selector.selected() as usize).cloned() else {
            return;
        };
        start.set_sensitive(false);
        selector.set_sensitive(false);
        status.set_label("Preparing share…");
        let (path, item) = (path.clone(), item.clone());
        let (weak, owner, stop) = (weak.clone(), owner.clone(), stop.clone());
        let (status, selector, qr, link, copy) = (
            status.clone(),
            selector.clone(),
            qr.clone(),
            link.clone(),
            copy.clone(),
        );
        glib::MainContext::default().spawn_local(async move {
            let cancel = stop.clone();
            let prepared = gio::spawn_blocking(move || -> Result<_, String> {
                item.check(&cancel)?;
                let share = Share::bind(interface, &path).map_err(|error| error.to_string())?;
                item.check(&cancel)?;
                let image = qr_png(&share.url)?;
                Ok((share, image))
            })
            .await;
            if stop.is_cancelled() || weak.upgrade().is_none_or(|dialog| !dialog.is_visible()) {
                return;
            }
            let begin = prepared
                .map_err(|_| "The share could not be prepared.".to_string())
                .and_then(|result| result)
                .and_then(|(share, png)| -> Result<_, String> {
                    let image = gdk::Texture::from_bytes(&glib::Bytes::from_owned(png))
                        .map_err(|error| error.to_string())?;
                    let url = share.url.clone();
                    let deadline = Instant::now() + LIFETIME;
                    let stopped = stop.clone();
                    let worker = std::thread::Builder::new()
                        .name("alpha-files-share".into())
                        .spawn(move || share.run(deadline, &stopped))
                        .map_err(|error| error.to_string())?;
                    Ok((image, url, deadline, worker))
                });
            let (image, url, deadline, worker) = match begin {
                Ok(session) => session,
                Err(error) => {
                    status.set_label(&error);
                    if let Some(start) = owner.upgrade() {
                        start.set_sensitive(true);
                    }
                    selector.set_sensitive(true);
                    return;
                }
            };
            qr.set_paintable(Some(&image));
            qr.set_visible(true);
            link.set_text(&url);
            link.set_visible(true);
            copy.set_visible(true);
            status.set_label("Sharing · 5:00 remaining");
            if let Some(dialog) = weak.upgrade() {
                dialog.set_response_label("close", "Stop Sharing");
            }
            glib::timeout_add_local(Duration::from_secs(1), move || {
                let Some(dialog) = weak.upgrade().filter(|dialog| dialog.is_visible()) else {
                    stop.cancel();
                    return glib::ControlFlow::Break;
                };
                if worker.is_finished() || !active(deadline, &stop) {
                    qr.set_paintable(gdk::Paintable::NONE);
                    qr.set_visible(false);
                    link.set_text("");
                    link.set_visible(false);
                    copy.set_visible(false);
                    status.set_label(if Instant::now() >= deadline {
                        "Link expired."
                    } else {
                        "Sharing ended."
                    });
                    dialog.set_response_label("close", "Close");
                    if let Some(start) = owner.upgrade() {
                        start.set_sensitive(true);
                    }
                    selector.set_sensitive(true);
                    return glib::ControlFlow::Break;
                }
                let seconds = deadline.saturating_duration_since(Instant::now()).as_secs() + 1;
                status.set_label(&format!(
                    "Sharing · {}:{:02} remaining",
                    seconds / 60,
                    seconds % 60
                ));
                glib::ControlFlow::Continue
            });
        });
    });
    dialog.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires local sockets and the disposable GTK fixture"]
    fn file_share_expiry() {
        let root = std::env::var_os("ALPHA_FILES_TEST_ROOT").unwrap();
        let path = std::path::PathBuf::from(root).join("share-expiry.txt");
        std::fs::write(&path, "disposable").unwrap();
        let interface = Interface {
            name: "Loopback test".into(),
            address: Ipv4Addr::LOCALHOST,
            mask: Ipv4Addr::new(255, 0, 0, 0),
        };
        let share = Share::bind(interface, &path).unwrap();
        let address = share.listener.local_addr().unwrap();
        let deadline = Instant::now() + Duration::from_millis(500);
        let worker = std::thread::spawn(move || share.run(deadline, &gio::Cancellable::new()));
        let mut stalled = TcpStream::connect(address).unwrap();
        stalled
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stalled.write_all(b"GET /").unwrap();
        worker.join().unwrap();
        assert!(matches!(stalled.read(&mut [0]), Ok(0) | Err(_)));
        assert!(TcpStream::connect(address).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "disposable");
    }
}
