#!/bin/bash
# Start a 1280x800 X desktop, expose it over VNC on localhost only (gx-vm bridges it
# to the panel through the node), then run gx-vm in the foreground.
set -e
Xvfb :1 -screen 0 1280x800x24 -nolisten tcp &
for _ in $(seq 50); do xdpyinfo -display :1 >/dev/null 2>&1 && break; sleep 0.1; done
# Qt apps publish their accessibility tree only when asked to; GTK apps always do.
export QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1
dbus-launch --exit-with-session startxfce4 >/tmp/xfce.log 2>&1 &
x11vnc -display :1 -localhost -rfbport "${GX_VNC_PORT:-5900}" -forever -shared -nopw -quiet >/tmp/x11vnc.log 2>&1 &
exec /usr/local/bin/gx-vm
