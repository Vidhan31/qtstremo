# GUI end-to-end testing via accessibility (AT-SPI)

How to drive the real Qt GUI repeatably for auth/profile flows, and the
contract automation must follow. Distilled from the live GUI runs that
verified login, profile create/switch/delete, logout, and guest mode.

## Launching an isolated instance

Never run E2E against the developer's real profile data. Use throwaway
XDG dirs and a throwaway account. First close any existing Stremio
session (`pkill -x stremio-qt`, then confirm `pgrep -x stremio-qt`
prints nothing): a second launch under the single-instance lock hands
off to the already-running session, so automation would drive the real
profile instead of the throwaway one.

```sh
mkdir -p /tmp/opencode/qt-live/data /tmp/opencode/qt-live/config \
         /tmp/opencode/qt-live/stremio-data
env -u LD_LIBRARY_PATH timeout 900 distrobox enter stremio-dev -- \
  env XDG_DATA_HOME=/tmp/opencode/qt-live/data \
      XDG_CONFIG_HOME=/tmp/opencode/qt-live/config \
      STREMIO_DATA_DIR=/tmp/opencode/qt-live/stremio-data \
      STREMIO_CREDENTIAL_STORE=memory \
      QT_QPA_PLATFORM=wayland ./qt/build/stremio-qt
```

Before driving it, verify the throwaway instance actually started —
`pgrep -a -x stremio-qt` shows the new process and a screenshot shows
its fresh window. If the launch handed off to a pre-existing session
(or failed outright), stop and fix that first; never proceed against a
session you did not start in this step.

Screenshots: `spectacle -b -n -o /tmp/opencode/qt-live/shot.png`.

Kill the app (`pkill -x stremio-qt`) before running `just qt-test`:
the test suite's real-session boot collides with a running instance's
single-instance lock and times out.

## The automation contract

Qt Quick accessibility (6.12) semantics that the driver must respect:

1. **Filter by the SHOWING state, always.** Inactive pages and picker
   modes stay in the raw AT-SPI tree (Qt's `Accessible.ignored` is
   per-item and does not cascade to children — verified in Qt source,
   `qquickaccessibleattached.cpp`, and empirically). Hidden nodes are
   correctly marked not-showing, which is what assistive tools (Orca)
   and this driver filter on. Counting raw tree nodes by name is
   meaningless: five “Sign in” buttons, three password fields, and two
   “Profile Name” fields coexist; typically exactly one is showing.
2. **Scope searches to the current dialog.** Dialogs retitle per mode:
   `Who is watching?` (pick), `Enter PIN for <name>`, `Create Profile`,
   `Edit <name>`. Find the dialog node first, then search inside it.
3. **Password fields have a blank accessible name** in AT-SPI (the
   bridge masks them). Identify them by role (`password text`) +
   showing + dialog scope. Never read field contents back into logs;
   check only that setting succeeded and verify visually via screenshot.
4. **Text entry needs no virtual keyboard.** Fields are plain
   `TextInput` with `Accessible.role: EditableText` (see
   `AppTextField.qml`), so AT-SPI `set_text_contents` works directly.
   With PyGObject the method names are `get_editable_text_iface()` /
   `get_text_iface()` and `set_text_contents()` on the accessible
   object — `query_editable_text()`/`query_text()` do not exist in the
   Gi bindings (calling them raises AttributeError).
5. **Buttons** expose a `Press` action; checkboxes/radios expose
   `Toggle` plus a readable CHECKED state. Focus via `grab_focus()` or
   the `Set Focus` action.
6. **Verify each step with a screenshot** (`spectacle`), not just
   action return values: a `Press` returning true is not proof the UI
   reached the expected screen.

## Driver sketch (Python + Gi.Atspi)

```python
import gi
gi.require_version('Atspi', '2.0')
from gi.repository import Atspi

SHOWING = Atspi.StateType.SHOWING

def showing(obj):
    try:
        return obj.get_state_set().contains(SHOWING)
    except Exception:
        return False

def find_showing(app, role, name):
    hits = []
    def walk(obj, depth=0):
        if obj is None or depth > 10: return
        try: r, n = obj.get_role_name(), obj.get_name() or ''
        except Exception: r, n = '?', ''
        if r == role and n == name and showing(obj): hits.append(obj)
        try:
            for j in range(obj.get_child_count()):
                walk(obj.get_child_at_index(j), depth + 1)
        except Exception: pass
    walk(app)
    return hits

def press(obj):
    for k in range(obj.get_n_actions()):
        if obj.get_action_name(k) == 'Press':
            return obj.do_action(k)
    return False
```

Account state is observable without screenshots: the top-bar button is
named `Account menu for <email>` only while signed in (plain
`Account menu` for guest), and the picker tile for the active profile
carries the selected state.
