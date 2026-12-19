import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import St from 'gi://St';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';

const launch = page => Gio.Subprocess.new(['/usr/bin/python3',
    '/usr/share/alpha-standard/experience.py', page], Gio.SubprocessFlags.NONE);
const monitorId = 'org.alpha.Monitor.Native';

export default class Island extends Extension {
    enable() {
        this.settings = this.getSettings();
        this.bg = new Gio.Settings({schema_id: 'org.gnome.desktop.background'});
        this.alerts = new Gio.Settings({schema_id: 'org.gnome.desktop.notifications'});
        this.button = new PanelMenu.Button(0.5, 'ALPHA Island');
        this.label = new St.Label({style: 'border-radius: 18px; background-color: #10152f; color: #89edff; padding: 3px 14px;'});
        this.button.add_child(this.label);
        this.button.menu.addAction('Open notification', () => Main.messageTray._notification?.activate());
        this.button.menu.addAction('Downloads and transfers', () => launch('Island'));
        for (const action of ['Previous', 'PlayPause', 'Next'])
            this.button.menu.addAction(action === 'PlayPause' ? 'Play / pause' : action,
                () => launch(action));
        this.button.menu.addAction('Activity preferences', () => launch('Spaces'));
        this.monitorLinks = [
            this.button.menu.addAction('Open ALPHA Monitor', () => this.launchMonitor(false)),
            this.button.menu.addAction('Open compact resource monitor', () => this.launchMonitor(true)),
        ];
        this.pinnedMonitors = new Map();
        this.shortcuts = this.button.menu.addAction('Open workspace shortcut', () => {
            const app = Gio.DesktopAppInfo.new(this.profile()?.shortcut ?? '');
            app?.launch([], global.create_app_launch_context(0, -1));
        });
        Main.panel.addToStatusArea(this.uuid, this.button, 0, 'right');
        this.connections = [];
        const watch = (obj, signal, fn) => this.connections.push([obj, obj.connect(signal, fn)]);
        // Adjust existing transitions only. Shell controls reduced motion and timing.
        const motion = new Gio.Settings({schema_id: 'org.gnome.shell'});
        const ease = actor => {
            if (motion.get_strv('enabled-extensions').includes('alpha-motion@alpha-os')) {
                for (const axis of ['scale-x', 'scale-y', 'opacity'])
                    actor?.get_transition(axis)?.set_progress_mode(Clutter.AnimationMode.EASE_OUT_CUBIC);
            }
        };
        for (const signal of ['map', 'unminimize']) {
            const wm = global.window_manager;
            this.connections.push([wm, wm.connect_after(signal, (_, actor) => ease(actor))]);
        }
        this.connections.push([global.window_manager,
            global.window_manager.connect_after('switch-workspace', () => {
                const animation = Main.wm._workspaceAnimation;
                if (animation?.gestureActive ||
                    !motion.get_strv('enabled-extensions').includes('alpha-motion@alpha-os'))
                    return;
                for (const monitor of animation?._switchData?.monitors ?? [])
                    monitor.get_transition('progress')?.set_progress_mode(Clutter.AnimationMode.EASE_IN_OUT_CUBIC);
            })]);
        watch(this.settings, 'changed::progress', () => this.refresh());
        watch(this.settings, 'changed::island', () => this.refresh());
        watch(this.settings, 'changed::monitor-in-island', () => this.syncMonitor());
        watch(Gio.AppInfoMonitor.get(), 'changed', () => this.syncMonitor());
        this.connections.push([global.window_manager,
            global.window_manager.connect_after('map', (_, actor) => this.pinMonitor(actor.meta_window))]);
        this.syncMonitor();
        watch(this.settings, 'changed::spaces', () => this.switchSpace());
        watch(global.workspace_manager, 'active-workspace-changed', () => this.switchSpace());
        watch(Main.messageTray, 'queue-changed', () => {
            const notification = Main.messageTray._notification;
            if (!notification || !this.alerts.get_boolean('show-banners'))
                return;
            this.notice = notification.title?.slice(0, 36);
            this.refresh();
            if (this.timer)
                GLib.Source.remove(this.timer);
            this.timer = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, 5, () => {
                this.timer = 0;
                this.notice = '';
                this.refresh();
                return GLib.SOURCE_REMOVE;
            });
        });
        this.cancel = new Gio.Cancellable();
        Gio.DBusProxy.new_for_bus(Gio.BusType.SYSTEM, Gio.DBusProxyFlags.NONE, null,
            'org.freedesktop.UPower', '/org/freedesktop/UPower/devices/DisplayDevice',
            'org.freedesktop.UPower.Device', this.cancel, (_src, result) => {
                try {
                    const proxy = Gio.DBusProxy.new_for_bus_finish(result);
                    if (!this.cancel || this.cancel.is_cancelled())
                        return;
                    this.power = proxy;
                    watch(proxy, 'g-properties-changed', () => this.refresh());
                    this.refresh();
                } catch (e) {
                    if (this.cancel)
                        console.warn(e.message);
                }
            });
        Main.wm.addKeybinding('search', this.settings, Meta.KeyBindingFlags.NONE,
            Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW, () => launch('Search'));
        this.switchSpace();
    }

    profile() {
        return JSON.parse(this.settings.get_string('spaces'))[global.workspace_manager.get_active_workspace_index()];
    }

    launchMonitor(compact) {
        const app = Gio.DesktopAppInfo.new(`${monitorId}.desktop`);
        if (!app)
            return;
        const context = global.create_app_launch_context(0, -1);
        if (compact)
            app.launch_action('Compact', context);
        else
            app.launch([], context);
    }

    syncMonitor() {
        const active = this.settings.get_boolean('monitor-in-island');
        const installed = Boolean(Gio.DesktopAppInfo.new(`${monitorId}.desktop`));
        for (const item of this.monitorLinks)
            item.visible = active && installed;
        if (active && installed) {
            for (const actor of global.get_window_actors())
                this.pinMonitor(actor.meta_window);
        } else {
            this.unpinMonitors();
        }
    }

    pinMonitor(window) {
        if (!this.settings.get_boolean('monitor-in-island') || !window ||
            this.pinnedMonitors.has(window) ||
            window.get_title() !== 'ALPHA Monitor · Compact' || window.is_above())
            return;
        const app = Shell.WindowTracker.get_default().get_window_app(window);
        if (window.get_gtk_application_id() !== monitorId && app?.get_id() !== `${monitorId}.desktop`)
            return;
        window.make_above();
        const id = window.connect('unmanaged', () => this.pinnedMonitors.delete(window));
        this.pinnedMonitors.set(window, id);
    }

    unpinMonitors() {
        for (const [window, id] of this.pinnedMonitors) {
            window.disconnect(id);
            window.unmake_above();
        }
        this.pinnedMonitors.clear();
    }

    switchSpace() {
        const p = this.profile();
        const saved = this.settings.get_string('baseline');
        if (p && !saved) {
            this.settings.set_string('baseline', JSON.stringify({
                light: this.bg.get_string('picture-uri'),
                dark: this.bg.get_string('picture-uri-dark'),
                alerts: this.alerts.get_boolean('show-banners'),
            }));
        }
        if (p || saved) {
            const base = JSON.parse(this.settings.get_string('baseline'));
            this.bg.set_string('picture-uri', p?.wallpaper || base.light);
            this.bg.set_string('picture-uri-dark', p?.wallpaper || base.dark);
            this.alerts.set_boolean('show-banners', p?.alerts ?? base.alerts);
            if (!p)
                this.settings.reset('baseline');
        }
        this.shortcuts.visible = Boolean(p?.shortcut);
        this.refresh();
    }

    refresh() {
        this.button.visible = this.settings.get_boolean('island');
        const battery = this.power?.get_cached_property?.('Percentage')?.deepUnpack();
        const info = this.settings.get_string('progress') || this.notice || this.profile()?.name || 'ALPHA';
        this.label.text = 'α   ' + info + (battery > 0 ? '   ·   ' + Math.round(battery) + '%' : '');
    }

    disable() {
        Main.wm.removeKeybinding('search');
        this.unpinMonitors();
        this.cancel?.cancel();
        this.cancel = null;
        if (this.timer)
            GLib.Source.remove(this.timer);
        this.timer = 0;
        this.notice = '';
        for (const [obj, id] of this.connections)
            obj.disconnect(id);
        this.connections = [];
        this.button.destroy();
        this.monitorLinks = null;
        this.power = null;
        const saved = this.settings.get_string('baseline');
        if (saved) {
            const base = JSON.parse(saved);
            this.bg.set_string('picture-uri', base.light);
            this.bg.set_string('picture-uri-dark', base.dark);
            this.alerts.set_boolean('show-banners', base.alerts);
            this.settings.reset('baseline');
        }
        this.settings = this.button = this.label = this.shortcuts = this.bg = this.alerts = null;
    }
}
