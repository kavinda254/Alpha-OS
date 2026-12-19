"""Expose fixture systemd and power-profile interfaces on a disposable bus."""
import sys
from pathlib import Path

from gi.repository import Gio, GLib


MANAGER = "org.freedesktop.systemd1"
MANAGER_PATH = "/org/freedesktop/systemd1"
UNIT_PATH = MANAGER_PATH + "/unit/alpha_2dfixture_2eservice"
PROFILE = "org.freedesktop.UPower.PowerProfiles"
bus = Gio.bus_get_sync(Gio.BusType.SESSION)


def register(path, name, xml, method=None, prop=None):
    node = Gio.DBusNodeInfo.new_for_xml(f"<node><interface name='{name}'>{xml}</interface></node>")
    assert bus.register_object(path, node.interfaces[0], method, prop, None)


def list_services(_bus, _sender, _path, _interface, method, args, invocation):
    assert args.unpack() == ([], ["*.service"])
    if method == "ListUnitsByPatterns":
        reply = GLib.Variant("(a(ssssssouso))", ([
            ("alpha-fixture.service", "Monitor fixture", "loaded", "active",
             "running", "", UNIT_PATH, 0, "", "/"),
        ],))
    else:
        reply = GLib.Variant("(a(ss))", ([
            ("/usr/lib/systemd/system/alpha-fixture.service", "enabled"),
            ("/usr/lib/systemd/system/unused-fixture.service", "disabled"),
        ],))
    invocation.return_value(reply)


register(MANAGER_PATH, MANAGER + ".Manager", """
    <method name="ListUnitsByPatterns">
        <arg type="as" direction="in"/><arg type="as" direction="in"/>
        <arg type="a(ssssssouso)" direction="out"/>
    </method>
    <method name="ListUnitFilesByPatterns">
        <arg type="as" direction="in"/><arg type="as" direction="in"/>
        <arg type="a(ss)" direction="out"/>
    </method>
""", method=list_services)


def properties(path, interface, values):
    xml = "".join(f"<property name='{key}' type='{signature}' access='read'/>"
                  for key, (signature, _) in values.items())

    def get_property(_bus, _sender, _path, _interface, key):
        return GLib.Variant(*values[key])

    register(path, interface, xml, prop=get_property)


properties(UNIT_PATH, MANAGER + ".Unit",
           {"FragmentPath": ("s", "/usr/lib/systemd/system/alpha-fixture.service")})
properties(UNIT_PATH, MANAGER + ".Service", {"MainPID": ("u", 123), "Result": ("s", "success")})
properties("/org/freedesktop/UPower/PowerProfiles", PROFILE, {"ActiveProfile": ("s", "balanced")})

for name in (MANAGER, PROFILE):
    result = bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                           "RequestName", GLib.Variant("(su)", (name, 4)), None,
                           Gio.DBusCallFlags.NONE, 1000, None)
    assert result.unpack() == (1,)

Path(sys.argv[1]).touch()
GLib.MainLoop().run()
