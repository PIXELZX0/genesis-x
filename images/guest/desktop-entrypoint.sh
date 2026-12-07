#!/bin/bash
# Start a 1280x800 X desktop, expose it over VNC on localhost only (gx-guest bridges it
# to the panel through the node), then run gx-guest in the foreground.
set -e
Xvfb :1 -screen 0 1280x800x24 -nolisten tcp &
for _ in $(seq 50); do xdpyinfo -display :1 >/dev/null 2>&1 && break; sleep 0.1; done
dbus-launch --exit-with-session startxfce4 >/tmp/xfce.log 2>&1 &
x11vnc -display :1 -localhost -rfbport "${GX_VNC_PORT:-5900}" -forever -shared -nopw -quiet >/tmp/x11vnc.log 2>&1 &
exec /usr/local/bin/gx-guest
