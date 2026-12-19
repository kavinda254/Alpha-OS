use std::cell::RefCell;
use std::ffi::{c_char, c_void, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use adw::prelude::*;
use glib::translate::{from_glib_none, ToGlibPtr};
use gtk::{gio, glib};

type SpawnCallback = unsafe extern "C" fn(
    *mut gtk::ffi::GtkWidget,
    libc::pid_t,
    *mut glib::ffi::GError,
    *mut c_void,
);

#[link(
    name = "libvte-2.91-gtk4.so.0",
    kind = "dylib",
    modifiers = "+verbatim"
)]
extern "C" {
    fn vte_terminal_new() -> *mut gtk::ffi::GtkWidget;
    fn vte_terminal_set_scrollback_lines(terminal: *mut gtk::ffi::GtkWidget, lines: libc::c_long);
    fn vte_terminal_spawn_async(
        terminal: *mut gtk::ffi::GtkWidget,
        pty_flags: libc::c_uint,
        directory: *const c_char,
        argv: *mut *mut c_char,
        env: *mut *mut c_char,
        spawn_flags: glib::ffi::GSpawnFlags,
        setup: glib::ffi::GSpawnChildSetupFunc,
        setup_data: *mut c_void,
        setup_destroy: glib::ffi::GDestroyNotify,
        timeout: libc::c_int,
        cancel: *mut gio::ffi::GCancellable,
        callback: Option<SpawnCallback>,
        callback_data: *mut c_void,
    );
}

const TERMINAL: &str = "files-vte-terminal";

pub fn has_focus(window: &adw::ApplicationWindow) -> bool {
    let mut focus = window.focus_widget();
    while let Some(widget) = focus {
        if widget.widget_name() == TERMINAL {
            return true;
        }
        focus = widget.parent();
    }
    false
}

pub struct Panel {
    mount: gtk::Box,
    close: RefCell<glib::WeakRef<gtk::Button>>,
}

impl Panel {
    pub fn new(content: &gtk::Box) -> Self {
        let mount = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&mount);
        Self {
            mount,
            close: RefCell::new(glib::WeakRef::new()),
        }
    }

    pub fn is_open(&self) -> bool {
        self.close.borrow().upgrade().is_some()
    }

    pub fn toggle(&self, directory: Option<&Path>, focus: &gtk::Widget) -> Result<(), String> {
        if let Some(close) = self.close.borrow().upgrade() {
            close.emit_clicked();
            return Ok(());
        }
        let directory = directory.ok_or("Choose a local folder.")?;
        let directory_arg = CString::new(directory.as_os_str().as_bytes())
            .map_err(|_| "The directory path is invalid.")?;
        let shell = std::env::var_os("SHELL")
            .filter(|shell| Path::new(shell).is_absolute() && Path::new(shell).is_file())
            .unwrap_or_else(|| "/bin/sh".into());
        let shell = CString::new(shell.as_bytes()).map_err(|_| "The shell path is invalid.")?;
        let mut argv = [shell.as_ptr().cast_mut(), ptr::null_mut()];
        let cancel = gio::Cancellable::new();

        // VTE returns a floating GTK4 widget reference. from_glib_none sinks it.
        let terminal: gtk::Widget = unsafe { from_glib_none(vte_terminal_new()) };
        terminal.set_widget_name(TERMINAL);
        terminal.set_hexpand(true);
        terminal.set_size_request(-1, 160);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        header.add_css_class("files-footer");
        let title = gtk::Label::builder()
            .label(format!("Terminal · {}", directory.display()))
            .hexpand(true)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        let close = crate::browser::tool(
            "window-close-symbolic",
            "Close terminal",
            "files-close-terminal",
        );
        header.append(&title);
        header.append(&close);
        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body.append(&terminal);
        if let Some(scrollable) = terminal.dynamic_cast_ref::<gtk::Scrollable>() {
            body.append(&gtk::Scrollbar::new(
                gtk::Orientation::Vertical,
                scrollable.vadjustment().as_ref(),
            ));
        }
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        panel.append(&header);
        panel.append(&body);
        self.mount.append(&panel);
        let mount = self.mount.downgrade();
        let panel_weak = panel.downgrade();
        let focus = focus.downgrade();
        let cancel_spawn = cancel.clone();
        close.connect_clicked(move |_| {
            cancel_spawn.cancel();
            if let (Some(mount), Some(panel)) = (mount.upgrade(), panel_weak.upgrade()) {
                mount.remove(&panel);
                if let Some(focus) = focus.upgrade().filter(|focus| focus.is_mapped()) {
                    focus.grab_focus();
                }
            }
        });
        let close = close.downgrade();
        self.close.replace(close.clone());
        terminal.connect_local("child-exited", false, move |_| {
            // Remove the widget once VTE has finished dispatching the child signal.
            let close = close.clone();
            glib::idle_add_local_once(move || {
                if let Some(close) = close.upgrade() {
                    close.emit_clicked();
                }
            });
            None
        });

        // VTE copies the arguments for the asynchronous spawn. The callback owns its label handle.
        unsafe {
            vte_terminal_set_scrollback_lines(terminal.as_ptr(), 2_000);
            vte_terminal_spawn_async(
                terminal.as_ptr(),
                0,
                directory_arg.as_ptr(),
                argv.as_mut_ptr(),
                ptr::null_mut(),
                0,
                None,
                ptr::null_mut(),
                None,
                10_000,
                cancel.to_glib_none().0,
                Some(spawn_finished),
                Box::into_raw(Box::new(title.downgrade())).cast(),
            );
        }
        terminal.grab_focus();
        Ok(())
    }
}

unsafe extern "C" fn spawn_finished(
    _: *mut gtk::ffi::GtkWidget,
    _: libc::pid_t,
    error: *mut glib::ffi::GError,
    data: *mut c_void,
) {
    let title = Box::from_raw(data.cast::<glib::WeakRef<gtk::Label>>());
    if !error.is_null() {
        if let Some(title) = title.upgrade() {
            let error: glib::Error = from_glib_none(error);
            title.set_label(&format!("Could not start the shell. {error}"));
        }
    }
}
