"""MPRIS bridge for the ALPHA Player application."""
import math

from gi.repository import Gio, GLib

NAME = "org.mpris.MediaPlayer2.alpha_player"
PATH = "/org/mpris/MediaPlayer2"
ROOT = "org.mpris.MediaPlayer2"
PLAYER = ROOT + ".Player"
NO_TRACK = PATH + "/TrackList/NoTrack"

PROPERTIES = {
    ROOT: {"CanQuit": "b", "CanRaise": "b", "HasTrackList": "b", "Identity": "s",
           "DesktopEntry": "s", "SupportedUriSchemes": "as", "SupportedMimeTypes": "as"},
    PLAYER: {"PlaybackStatus": "s", "Rate": "d", "Metadata": "a{sv}", "Volume": "d",
             "Position": "x", "MinimumRate": "d", "MaximumRate": "d", "CanGoNext": "b",
             "CanGoPrevious": "b", "CanPlay": "b", "CanPause": "b", "CanSeek": "b", "CanControl": "b"},
}
METHODS = {
    ROOT: {"Raise": (), "Quit": ()},
    PLAYER: {"Next": (), "Previous": (), "Pause": (), "PlayPause": (), "Stop": (), "Play": (),
             "Seek": ("x",), "SetPosition": ("o", "x"), "OpenUri": ("s",)},
}


def interface_xml(interface):
    methods = "".join(f"<method name='{name}'>" + "".join(
        f"<arg type='{signature}' direction='in'/>" for signature in args) + "</method>"
        for name, args in METHODS[interface].items())
    properties = "".join(f"<property name='{name}' type='{signature}' access='"
                         f"{'readwrite' if name in ('Rate', 'Volume') else 'read'}'/>"
                         for name, signature in PROPERTIES[interface].items())
    signals = "<signal name='Seeked'><arg name='Position' type='x'/></signal>" if interface == PLAYER else ""
    return f"<interface name='{interface}'>{methods}{properties}{signals}</interface>"


class Mpris:
    def __init__(self, connection, controller):
        self.connection = connection
        self.controller = controller
        self.last = {}
        xml = "<node>" + "".join(map(interface_xml, PROPERTIES)) + "</node>"
        self.info = Gio.DBusNodeInfo.new_for_xml(xml)
        self.exports = [connection.register_object(PATH, interface, self.method, self.get, self.set)
                        for interface in self.info.interfaces]
        self.owner = Gio.bus_own_name_on_connection(connection, NAME, Gio.BusNameOwnerFlags.NONE, None, None)

    def close(self):
        Gio.bus_unown_name(self.owner)
        for export in self.exports:
            self.connection.unregister_object(export)

    def get(self, _connection, _sender, _path, interface, name):
        value = self.controller.mpris_values(interface)[name]
        return GLib.Variant(PROPERTIES[interface][name], value)

    def set(self, _connection, _sender, _path, _interface, name, value):
        amount = value.get_double()
        if not math.isfinite(amount):
            return False
        if name == "Rate":
            return self.controller.set_rate(amount)
        if name == "Volume":
            self.controller.set_volume(amount, unmute=True)
            return True
        return False

    def method(self, _connection, _sender, _path, interface, name, parameters, invocation):
        try:
            self.controller.mpris_call(name, parameters.unpack())
        except (OSError, ValueError) as error:
            invocation.return_dbus_error("org.freedesktop.DBus.Error.InvalidArgs", str(error))
        else:
            invocation.return_value(None)

    def publish(self):
        current = self.controller.mpris_values(PLAYER)
        current.pop("Position")
        changed = {key: GLib.Variant(PROPERTIES[PLAYER][key], value)
                   for key, value in current.items() if self.last.get(key) != value}
        self.last = current
        if changed:
            self.connection.emit_signal(None, PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged",
                                        GLib.Variant("(sa{sv}as)", (PLAYER, changed, [])))

    def seeked(self, position):
        self.connection.emit_signal(None, PATH, PLAYER, "Seeked", GLib.Variant("(x)", (position,)))
