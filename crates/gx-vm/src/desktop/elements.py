"""Prints the controls of the active window as its accessibility tree has them.

Run by gx-vm with: pid of the window, the place on the screen of what the app draws in it
(x y), and the factor from the screen to screenshot pixels. Every line is a control with
the point to click it at, in screenshot pixels. Exit code 3: no accessibility tree.
"""
import sys
import time

try:
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi
except (ImportError, ValueError) as e:
    print(e, file=sys.stderr)
    sys.exit(3)

pid, win_x, win_y = (int(a) for a in sys.argv[1:4])
scale = float(sys.argv[4])
deadline = time.monotonic() + 12
MAX_LINES = 3000
S = Atspi.StateType

# What a person uses, by role name; the rest is only shown when it has a name of its own.
CONTROLS = {
    "push button", "button", "toggle button", "check box", "radio button", "switch", "menu item", "menu",
    "check menu item", "radio menu item", "combo box", "entry", "text", "password text", "spin button", "slider",
    "page tab", "link", "list item", "table cell", "tree item", "icon", "terminal", "document text", "scroll bar",
    "push button menu", "document frame", "editbar", "table column header", "table row", "color chooser",
}
LABELS = {"label", "heading", "status bar", "notification", "alert", "dialog", "frame", "window", "tool tip", "static"}
STATES = (
    (S.CHECKED, "checked"), (S.PRESSED, "pressed"), (S.SELECTED, "selected"), (S.EXPANDED, "expanded"),
    (S.FOCUSED, "focused"),
)
NEVER_LISTED = {"scroll bar"}
# GTK 4 calls a password field a text field like any other, so its name has to tell.
SECRET_NAMES = ("password", "passphrase", "passcode", "secret", "pin code", "비밀번호", "암호", "パスワード", "密码", "密碼")

Atspi.init()
Atspi.set_timeout(1500, 3000)
desktop = Atspi.get_desktop(0)
apps = [a for a in (desktop.get_child_at_index(i) for i in range(desktop.get_child_count())) if a]


def process(app):
    try:
        return app.get_process_id()
    except Exception:
        return -1


mine = [a for a in apps if process(a) == pid]
if not mine:
    # A sandboxed or wrapped app has another pid than its window: take the one that is active.
    for a in apps:
        try:
            tops = [a.get_child_at_index(i) for i in range(a.get_child_count())]
            if any(w and w.get_state_set().contains(S.ACTIVE) for w in tops):
                mine = [a]
                break
        except Exception:
            continue
if not mine:
    names = sorted({a.get_name() or "?" for a in apps})
    print("the active window shows no accessibility tree; apps that do: " + (", ".join(names) or "none"), file=sys.stderr)
    sys.exit(3)

lines = []
more = 0


def squash(s, n):
    s = " ".join((s or "").replace("\ufffc", " ").split())
    return s if len(s) <= n else s[: n - 1] + "…"


def text_of(node):
    try:
        t = node.get_text_iface()
        if t:
            return squash(Atspi.Text.get_text(t, 0, min(Atspi.Text.get_character_count(t), 400)), 200)
    except Exception:
        pass
    return ""


def value_of(node):
    try:
        v = node.get_value_iface()
        return f"{v.get_current_value():g}" if v else ""
    except Exception:
        return ""


def add(line):
    global more
    if len(lines) < MAX_LINES:
        lines.append(line)
    else:
        more += 1


def walk(node, depth, coords, offset, inside):
    """`offset` is what turns places in `coords` into places on the screen."""
    if time.monotonic() > deadline or depth > 60:
        return
    try:
        states = node.get_state_set()
        role = node.get_role_name()
        if not states.contains(S.SHOWING) and depth > 0 and role != "application":
            return
        try:
            box = node.get_extents(coords)
        except Exception:
            box = None
        name = squash(node.get_name(), 120)
        count = node.get_child_count()
        named = role in LABELS and name and name != inside
        if role not in NEVER_LISTED and (role in CONTROLS or named) and box and box.width > 0 and box.height > 0:
            s = role
            if name:
                s += f' "{name}"'
            marks = [m for k, m in STATES if states.contains(k)]
            if role in CONTROLS and not states.contains(S.SENSITIVE) and not states.contains(S.ENABLED):
                marks.append("disabled")
            if states.contains(S.CHECKABLE) and "checked" not in marks:
                marks.append("unchecked")
            if marks:
                s += f" [{', '.join(marks)}]"
            x = round((box.x + offset[0] + box.width / 2) * scale)
            y = round((box.y + offset[1] + box.height / 2) * scale)
            s += f" ({x}, {y})"
            if role in ("entry", "text", "document text", "terminal", "editbar"):
                t = text_of(node)
                if t and any(n in name.lower() for n in SECRET_NAMES):
                    t = "(filled)"
                if t:
                    s += f": {t}"
            elif role in ("slider", "spin button"):
                s += f": {value_of(node)}"
            add(s)
        # A long table or list: what is on screen, asked for piece by piece.
        for i in range(min(count, 2000)):
            if time.monotonic() > deadline:
                return
            child = node.get_child_at_index(i)
            if child:
                walk(child, depth + 1, coords, offset, name or inside)
    except Exception:
        return


def is_active(top):
    try:
        return top.get_state_set().contains(S.ACTIVE)
    except Exception:
        return False


for app in mine:
    tops = [app.get_child_at_index(i) for i in range(app.get_child_count())]
    tops = [t for t in tops if t]
    if app.get_toolkit_name() == "GTK" and not (app.get_toolkit_version() or "").startswith(("2.", "3.")):
        # GTK 4 only knows places within a window, and the place known here is the active one's.
        for top in [t for t in tops if is_active(t)] or tops[:1]:
            walk(top, 0, Atspi.CoordType.WINDOW, (win_x, win_y), "")
    else:
        for top in tops:
            walk(top, 0, Atspi.CoordType.SCREEN, (0, 0), "")
print("\n".join(lines))
if more:
    print(f"… and {more} more controls")
if time.monotonic() > deadline:
    print("… the app answers slowly, so this is a part of its controls")
