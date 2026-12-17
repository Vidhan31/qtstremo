# QML type compiler (qmltc) status

State of the Qt 6.12 QML type compiler (`qmltc`) in this codebase, the
blockers found on Qt 6.12.1, and what to check before enabling it for
real. Recorded from the December 2026 audit follow-up work.

## Current state

qmltc is wired up behind the `STREMIO_ENABLE_QMLTC` CMake option
(default off) in `qt/CMakeLists.txt`:

- On: `ENABLE_TYPE_COMPILER` is passed to `qt_add_qml_module`, and the
  private modules the generated code needs are found and linked
  (`QmlPrivate`, `QuickPrivate`, `QuickLayoutsPrivate`,
  `QuickTemplates2Private`, `QuickDialogs2`, `QuickDialogs2Private`,
  `QuickDialogs2UtilsPrivate`). Generated `.qmltc/` translation units
  get the same `-Werror` relaxation as qmlcachegen output.
- `src/ui/Main.qml` is skipped via `QT_QML_SKIP_TYPE_COMPILER` and
  stays on qmlcachegen. `main.cpp` therefore keeps instantiating the
  root window through `QQmlComponent`.
- Off (default): no private modules, no qmltc. Identical runtime
  behavior.

Build both ways (inside `stremio-dev`, with the usual `VCPKG_*` /
`QT_DIR` exports from the Justfile `_in-env` recipe):

```sh
cd qt
cmake --preset linux-qt6-debug -DSTREMIO_ENABLE_QMLTC=ON
cmake --build --preset build-debug
ctest --preset test-debug
```

Both modes build and pass ctest on Qt 6.12.1. That proves the QML
compiles under qmltc. It does not prove the generated code runs
correctly, because nothing instantiates generated types in this mode
(see below).

Why so little benefit today: qmlcachegen already compiles 100% of
bindings and functions to C++ (`just qt-ci` reports 4254 of 4254).
Generated types only help if C++ constructs them directly, replacing
`QQmlComponent` creation. The one place that matters is the root
window in `main.cpp`, and that is exactly what is blocked.

## Blocker 1: LayoutMirroring symbols are not exported

`Main.qml` sets attached properties on the window content item:

```qml
contentItem.LayoutMirroring.enabled: ThemeHelper.systemRightToLeft
contentItem.LayoutMirroring.childrenInherit: true
```

qmltc-generated code for those lines calls methods on
`QQuickLayoutMirroringAttached`. No Qt 6.12.1 shared library exports
those symbols. Verified in the distrobox Qt install:

- `nm -D -C` on `libQt6Quick.so.6.12.1`, `libQt6QuickLayouts.so`, and
  `qml/QtQuick/Layouts/libqquicklayoutsplugin.so` shows no
  `QQuickLayoutMirroringAttached` symbols. The class is declared in
  `QtQuick/private/qquickitem_p.h` without an export macro, so it has
  hidden visibility.
- Linking the layouts plugin library does not help. Its dynamic
  symbol table holds only the registration entry point.

This is the documented "apps must link private Qt libraries" caveat,
but linking is not sufficient here: the symbols do not exist in any
linkable library in this build.

### Workaround tried

Move the two assignments out of `Main.qml` into a helper QML file in
its own module (`Stremio.Mirroring`), compiled only with qmlcachegen,
and load it by URL from `Main.qml` through a `Loader`. The engine
resolves the attached type dynamically, so no generated code
references the missing symbols. Details that mattered:

- Instantiating the helper as a component type (`MirroringHelper {}`)
  fails: qmltc refuses QML-defined base types from another module
  ("Can't compile the QML base type ... because it lives in
  Stremio.Mirroring instead of the current file's Stremio QML
  module"). This is the documented limitation for imported modules
  that consist of QML-defined types.
- Loading by URL through `Loader` works. The helper exposes plain
  `target` / `rtlEnabled` properties (not `required`, since the
  `Loader` item completes before `Main.qml` assigns them in
  `onLoaded`) and applies both attached properties with `Binding`
  elements guarded by `when: target !== null`.
- qmltc needs the helper module's qmldir on its import path only if
  `Main.qml` imports the module. With the Loader-by-URL approach it
  does not import it, and no `IMPORT_PATH` is needed.
- The helper module still needs its plugin linked into the app and
  the test binary (`Q_IMPORT_QML_PLUGIN(Stremio_MirroringPlugin)`),
  and an `add_dependencies` edge so its resources exist before
  `Main.qml` resources are packaged.

With that workaround, `Main.qml` compiles under qmltc, the generated
`Stremio::Main` type links, and `main.cpp` can construct it directly
(`new Stremio::Main(&engine)` with the generated header on the
include path, plus the private modules linked into the executable).

## Blocker 2: generated SettingsPage registers an id on the wrong context

Running the app built that way (offscreen smoke run, killed after a
few seconds) logged:

```
ASSERT: "20 < parentContext->numIdValues()" in file settingspage.cpp
```

The generated `SettingsPage` code calls `setIdValue(20 /* id:
tidbApiKeyField */, this)` on a parent context that has at most 20 id
slots. The field sits inside a `SettingsRow` component, and qmltc
passes the wrong context across that component boundary.

Consequences:

- Debug builds abort at startup. The failed `Q_ASSERT` goes through
  `qFatal`, so the process dies during `SettingsPage` construction
  before the window finishes coming up. In the smoke run it dumped
  core within a second of launch.
- Release builds compile the assert out. `setIdValue(20)` on a
  too-small vector is an out-of-bounds write.

This is not specific to one id, nor to `property alias`. `SettingsPage.qml`
has six more field ids in the same pattern (`newServerUrlField`,
`customCacheSizeField`, `btProxyHostField`, `btProxyPortField`,
`btProxyUsernameField`, `btProxyPasswordField`). Testing on Qt 6.12.1
showed two deeper problems with the same root cause:

- Switching `SettingsRow.qml` from `default property alias controlData`
  to a plain `default property list<Item> controlData` (with
  `Component.onCompleted` reparenting) still hit the exact same
  `numIdValues()` assert on `tidbApiKeyField`. Any QML wrapper
  component passes its own `QQmlContext` down to slotted children.
- Removing all 7 field ids from `SettingsPage.qml` got past the
  `numIdValues()` assert, `AuthPage`, `BoardPage`, `DiscoverPage`,
  `LibraryPage`, `AddonsPage`, `CalendarPage`, and `SearchPage`, but
  `stremio-qt` still segfaulted inside `SettingsPage::QML_setComplexBindings`
  on the "Clear search history" `AppButton` inside `SettingsRow`:
  bindings on children inside `SettingsRow` that reference
  `settingsPageRoot` resolve id `0` against `SettingsRow` instead of
  `SettingsPage`.

The test suite does not catch this. `test_bridge` loads `Main.qml`
through `QQmlComponent`, which uses the qmlcachegen-compiled files,
not the generated types. Only running the real executable exercises
the generated root. Any future enablement needs a smoke test that
constructs the generated root type and opens SettingsPage.

## Blocker 3: `T.Popup` (`DialogShell`) crashes in `QML_setComplexBindings`

Testing `Stremio::Main(&engine)` on Qt 6.12.1 also uncovered two
`T.Popup` (`DialogShell`) runtime crashes during `QML_setComplexBindings`:

1. **`anchors.centerIn: T.Overlay.overlay`** on all 6 `DialogShell`
   dialogs (`PasswordResetDialog`, `DeleteAccountDialog`,
   `AddonDetailsDialog`, `ShareDialog`, `CatalogCustomizationDialog`,
   `SpotlightCatalogsDialog`) emits
   `QQmlCppBinding::createBindingForNonBindable(..., static_cast<QQuickPopupPrivate*>(QObjectPrivate::get(this))->getAnchors(), ...)`
   and segfaults in `libQt6Qml.so.6`. Replacing those 6 `anchors.centerIn`
   lines with `x`/`y` window-centering bindings in `DialogShell.qml`
   resolved this crash.
2. **Root `QProperty` bindings referencing deferred `contentItem`
   children:** `qmltc` defers `Popup.contentItem` via
   `QQmlData::deferData(...)`, then evaluates root bindings like
   `firstFocusItem`, `firstTrapItem`, and `lastTrapItem` in
   `QML_setComplexBindings` before `contentItem` exists, segfaulting.
   Assigning those properties inside `contentItem`'s
   `Component.onCompleted` (and `Binding` for dynamic expressions)
   resolved this crash.

## Blocker 4: Remaining inline `component` issues

- `DetailsPage.qml`'s inline `component PillGroup` with
  `default property alias content: groupRow.data` generated invalid C++
  (`listprop_content = this->();`) when `Main.qml` was compiled with
  `qmltc`.
- `SettingsPage.qml`'s inline `component SectionHeader` segfaulted in
  `QML_setComplexBindings`.

Extracting both into standalone files under `qt/src/ui/components/`
resolved both issues (matching `ShortcutKeyBadge` and
`SidebarNavButton` below).

## What already had to change for qmltc to compile the tree

- Inline `component` declarations in `SettingsPage.qml`
  (`ShortcutKeyBadge`, `SidebarNavButton`) made qmltc 6.12.1 emit a
  deferred-binding reference to the bare inline type name, which
  does not compile. Both now live in their own files under
  `qt/src/ui/components/`. `SidebarNavButton` takes a
  `pageActiveSection` property and emits `activated(int)` instead of
  reaching into `settingsPageRoot` by id.
- Skipping a file with `QT_QML_SKIP_TYPE_COMPILER` only works if no
  compiled file references it. Skipping `SettingsPage.qml` broke the
  generated `Main.qml` code, which expects a compiled `SettingsPage`
  class. `Main.qml` itself is skipped today because nothing compiled
  references the root type.

## Qt Bug Tracker references

Checked against `qt-project.atlassian.net` (`QTBUG`) on Qt 6.12.1:

- **`QTBUG-148308`** (Reported, affects 6.12.0): cross-module QML base
  types (`qmltc: support using QML-defined types from other QML modules`).
- **`QTBUG-139142`** (Closed/Fixed in 6.10.0 Beta2): `qmltc: Assertion
  when instantiating a "cross-nested" class` — same `numIdValues()`
  symptom, but Blocker 2 still reproduces on Qt 6.12.1.
- **No open `QTBUG` found** for: `QQuickLayoutMirroringAttached`
  unexported symbols, `T.Popup` `anchors.centerIn: T.Overlay.overlay`
  crash, `T.Popup` deferred `contentItem` binding crash, or inline
  `component` `default property alias` generating `this->()`.

## Switching on generated types later

Check these on a Qt upgrade before flipping the default or using
`Stremio::Main` from `main.cpp`:

1. Symbols exported? Re-run the `nm -D -C` checks above against the
   new Qt libs. If `QQuickLayoutMirroringAttached` methods appear,
   the helper module workaround is unnecessary and the two
   `LayoutMirroring` lines can go back into `Main.qml`.
2. Context & `Popup` bugs fixed? Build with the helper workaround (plus
   the `DialogShell` and inline-component workarounds if still needed),
   run the app offscreen and on Wayland, and verify `Stremio::Main(&engine)`
   boots without `numIdValues` asserts or `QML_setComplexBindings`
   segfaults, and that `SettingsPage` controls/dialogs work.
3. Generated API stability. qmltc does not guarantee that generated
   C++ stays source compatible between Qt versions. Our usage is one
   constructor call in `main.cpp` plus the generated header include.
   Keep it that way, and keep generated code out of public headers.

If all three pass, the remaining steps are small: add the helper
module (or revert to direct `LayoutMirroring`), drop the
`QT_QML_SKIP_TYPE_COMPILER` on `Main.qml`, switch `main.cpp` to
`new Stremio::Main(&engine)`, and add the runtime smoke coverage
described above. Until then, leave `STREMIO_ENABLE_QMLTC` off.
