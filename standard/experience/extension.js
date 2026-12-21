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
const filesId = 'org.alpha.Files.Native';
const playerId = 'org.alpha.Player';
const playerBus = 'org.mpris.MediaPlayer2.alpha_player';
const playerPath = '/org/mpris/MediaPlayer2';
const mediaInterface = 'org.mpris.MediaPlayer2.Player';

export default class Island extends Extension {
    enable() {
        this.settings = this.getSettings();
        this.bg = new Gio.Settings({schema_id: 'org.gnome.desktop.background'});
        this.spaceWallpaper = new Map();
        this.alerts = new Gio.Settings({schema_id: 'org.gnome.desktop.notifications'});
        this.button = new PanelMenu.Button(0.5, 'ALPHA Island');
        this.label = new St.Label({style: 'border-radius: 18px; background-color: #10152f; color: #89edff; padding: 3px 14px;'});
        this.button.add_child(this.label);
        this.button.menu.addAction('Open notification', () => Main.messageTray._notification?.activate());
        this.button.menu.addAction('Downloads and transfers', () => launch('Island'));
        this.filesLink = this.button.menu.addAction('ALPHA Files transfers',
            () => this.filesActions?.activate_action('show-transfers', null));
        this.filesLink.visible = false;
        for (const action of ['Previous', 'PlayPause', 'Next'])
            this.button.menu.addAction(action === 'PlayPause' ? 'Play / pause' : action,
                () => this.playerCommand(action));
        this.playerLink = this.button.menu.addAction('Open ALPHA Player', () => this.raisePlayer());
        this.playerLink.visible = false;
        this.pinnedVideos = new Map();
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
        watch(this.settings, 'changed::files-transfers-in-island', () => this.syncFiles());
        this.syncFiles();
        watch(Gio.AppInfoMonitor.get(), 'changed', () => this.syncMonitor());
        this.connections.push([global.window_manager,
            global.window_manager.connect_after('map', (_, actor) => this.pinMonitor(actor.meta_window))]);
        this.connections.push([global.window_manager,
            global.window_manager.connect_after('map', (_, actor) => this.pinVideo(actor.meta_window))]);
        for (const actor of global.get_window_actors())
            this.pinVideo(actor.meta_window);
        this.watchPlayer();
        this.syncMonitor();
        watch(this.settings, 'changed::spaces', () => this.switchSpace());
        watch(global.workspace_manager, 'active-workspace-changed', () => this.switchSpace());
        watch(this.bg, 'changed::picture-uri', () => this.rememberWallpaper('picture-uri', 'light'));
        watch(this.bg, 'changed::picture-uri-dark', () => this.rememberWallpaper('picture-uri-dark', 'dark'));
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
        Main.wm.addKeybinding('open-files', this.settings, Meta.KeyBindingFlags.NONE,
            Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW, () => this.launchFiles());
        this.switchSpace();
    }

    launchFiles() {
        const home = Gio.File.new_for_path(GLib.get_home_dir());
        const preferred = Gio.AppInfo.get_default_for_type('inode/directory', false);
        const fallback = this.settings.get_string('files-fallback');
        const candidates = [`${filesId}.desktop`, preferred?.get_id(), fallback,
            'nemo.desktop', 'org.gnome.Nautilus.desktop'];
        for (const id of new Set(candidates.filter(Boolean))) {
            try {
                const app = Gio.DesktopAppInfo.new(id);
                if (app?.launch([home], global.create_app_launch_context(0, -1)))
                    return;
            } catch (error) {
                console.warn(error.message);
            }
        }
        Main.notify('ALPHA Files', 'A file manager could not be started.');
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

    syncFiles() {
        if (!this.settings.get_boolean('files-transfers-in-island')) {
            this.stopFilesWatch();
            this.refresh();
            return;
        }
        if (this.filesWatch)
            return;
        this.filesWatch = Gio.bus_watch_name(Gio.BusType.SESSION, filesId,
            Gio.BusNameWatcherFlags.NONE, (connection, name) => {
                this.disconnectFilesActions();
                this.filesActions = Gio.DBusActionGroup.get(connection, name, '/org/alpha/Files/Native');
                this.filesSignals = ['action-added', 'action-state-changed', 'action-removed']
                    .map(signal => this.filesActions.connect(signal, () => this.refresh()));
                this.refresh();
            }, () => {
                this.disconnectFilesActions();
                this.refresh();
            });
    }

    disconnectFilesActions() {
        for (const signal of this.filesSignals ?? [])
            this.filesActions.disconnect(signal);
        this.filesSignals = [];
        this.filesActions = null;
    }

    stopFilesWatch() {
        if (this.filesWatch)
            Gio.bus_unwatch_name(this.filesWatch);
        this.filesWatch = 0;
        this.disconnectFilesActions();
    }

    watchPlayer() {
        const cancel = new Gio.Cancellable();
        this.playerCancel = cancel;
        Gio.DBusProxy.new_for_bus(Gio.BusType.SESSION, Gio.DBusProxyFlags.DO_NOT_AUTO_START,
            null, playerBus, playerPath, mediaInterface, cancel, (_source, result) => {
                try {
                    const proxy = Gio.DBusProxy.new_for_bus_finish(result);
                    if (this.playerCancel !== cancel || cancel.is_cancelled())
                        return;
                    this.player = proxy;
                    for (const signal of ['notify::g-name-owner', 'g-properties-changed'])
                        this.connections.push([proxy, proxy.connect(signal, () => this.refresh())]);
                    this.refresh();
                } catch (error) {
                    if (!cancel.is_cancelled())
                        console.warn(error.message);
                }
            });
    }

    playerStatus() {
        return this.player?.get_name_owner()
            ? this.player.get_cached_property('PlaybackStatus')?.deepUnpack() : null;
    }

    playerCommand(action) {
        if (['Playing', 'Paused'].includes(this.playerStatus())) {
            this.player.call(action, null, Gio.DBusCallFlags.NO_AUTO_START, 2000,
                this.playerCancel, (proxy, result) => {
                    try {
                        proxy.call_finish(result);
                    } catch (error) {
                        if (this.playerCancel && !this.playerCancel.is_cancelled())
                            console.warn(error.message);
                    }
                });
        } else {
            launch(action);
        }
    }

    raisePlayer() {
        if (!this.player?.get_name_owner())
            return;
        this.player.get_connection().call(playerBus, playerPath, 'org.mpris.MediaPlayer2',
            'Raise', null, null, Gio.DBusCallFlags.NO_AUTO_START, 2000, this.playerCancel, null);
    }

    pinVideo(window) {
        if (!window || window.is_above() || this.pinnedVideos.has(window) ||
            window.get_title() !== 'ALPHA Player · Picture-in-Picture')
            return;
        const app = Shell.WindowTracker.get_default().get_window_app(window);
        if (window.get_gtk_application_id() !== playerId && app?.get_id() !== `${playerId}.desktop`)
            return;
        window.make_above();
        const id = window.connect('unmanaged', () => this.pinnedVideos.delete(window));
        this.pinnedVideos.set(window, id);
    }

    rememberWallpaper(key, variant) {
        const saved = this.settings.get_string('baseline');
        const uri = this.bg.get_string(key);
        const applied = this.spaceWallpaper.get(key);
        this.spaceWallpaper.delete(key);
        if (!saved || uri === applied)
            return;
        const base = JSON.parse(saved);
        base[variant] = uri;
        this.settings.set_string('baseline', JSON.stringify(base));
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
            for (const [key, fallback] of [['picture-uri', base.light], ['picture-uri-dark', base.dark]]) {
                const uri = p?.wallpaper || fallback;
                this.spaceWallpaper.set(key, uri);
                this.bg.set_string(key, uri);
            }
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
        const [running, queued] = this.filesActions?.has_action('transfer-status')
            ? this.filesActions.get_action_state('transfer-status').deepUnpack() : [0, 0];
        const transfers = running + queued;
        this.filesLink.visible = transfers > 0 && this.filesActions?.has_action('show-transfers');
        const fileActivity = transfers > 0 ? `${transfers} file ${transfers === 1 ? 'transfer' : 'transfers'}` : '';
        const status = this.playerStatus();
        const title = this.player?.get_cached_property('Metadata')
            ?.lookup_value('xesam:title', null)?.deepUnpack().trim();
        const media = title && status === 'Playing' ? title.slice(0, 30) : '';
        this.playerLink.visible = Boolean(this.player?.get_name_owner());
        const info = this.settings.get_string('progress') || fileActivity || this.notice || media ||
            this.profile()?.name || 'ALPHA';
        this.label.text = 'α   ' + info + (battery > 0 ? '   ·   ' + Math.round(battery) + '%' : '');
    }

    disable() {
        Main.wm.removeKeybinding('search');
        Main.wm.removeKeybinding('open-files');
        this.stopFilesWatch();
        this.unpinMonitors();
        this.playerCancel?.cancel();
        this.playerCancel = null;
        for (const [window, id] of this.pinnedVideos) {
            window.disconnect(id);
            window.unmake_above();
        }
        this.pinnedVideos.clear();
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
        this.filesLink = null;
        this.player = this.playerLink = null;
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
