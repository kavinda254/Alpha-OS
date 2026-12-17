# ALPHA OS Standard 2.0 · Power

Development component. The existing ISO archives predate this app.

From this directory run `python3 -m unittest -v` for the mocked backend tests.
These require only Python 3. On an Ubuntu desktop with python3-gi,
gir1.2-gtk-3.0 and a working powerprofilesctl service, launch
`python3 alpha_power.py` as the signed-in user. Check the existing power
manager before installing a competing service.

Record the original mode with `powerprofilesctl get`. Compare the buttons
with `powerprofilesctl list`. Select each available mode and check the
reported value independently with `powerprofilesctl get`. Restore the
original mode. Refresh after changing settings elsewhere or after an error.
Performance may be unavailable on older hardware.

The staged desktop provides Boost. Eco maps to power-saver and Turbo to
performance. The optional alpha-zram.service is disabled by default.
In a disposable 4 GiB VM without another swap manager, use
`sudo systemctl start alpha-zram` and verify with `swapon --show`.
Expect a new zram swap device with capacity half of detected memory.
Reboot the VM to clear the trial. Never test on a host with existing ZRAM.
