# QML styling guide

How visual styling is organized in `qt/src/ui/`, and the rules that keep
it from drifting. Enforced by `qt/scripts/check-style.sh` (pre-commit
`qt-style-check` hook and `just qt-lint`).

## Tokens first — `theme/Theme.qml`

`Theme` is the single source for color, type, spacing, radii, sizes and
motion. Rules:

- No raw hex colors outside `Theme.qml` (`"#rrggbb"` / `"#aarrggbb"`
  literals fail the style check). Alpha-over-artwork gradients use the
  `imageScrim*` / `previewScrim*` tokens, which also raise their floor
  in high-contrast mode. Brand/state fills that repeat (`redditOrange`,
  `appleFill*`, `successFillHover`, …) belong in `Theme` too — if a hex
  appears twice, it is a token.
- No literal `font.pixelSize`, `duration`, or `iconSize`. Type sizes
  come from the modular scale (`fontDisplay`…`fontMicro`, all scaled by
  `Theme.uiScale` = in-app interface scale × OS font scale); durations
  from `animFast`/`animNormal`/`animBusy` (all collapse to 0 under
  reduced motion); icon sizes from `iconXs`…`icon5xl`.
- Weights: headings are `Font.DemiBold`, body `Font.Normal`/`Medium`.
  `Font.Bold` is reserved for small labels/badges/eyebrows. Wrapped
  paragraph text sets `lineHeight: Theme.lineHeightBody`.
- Spacing/radii/heights come from `space*` / `radius*` / control-height
  tokens. Interactive elements never go below `Theme.touchTargetMin`
  (36px; WCAG 2.2 AA target size is 24px — 44px AAA is deliberately not
  the floor for this dense desktop UI). Overrides like
  `implicitHeight: 36` must use the token, not the literal.
- Dialogs size via `dialogWidth*`/`dialogHeight*` tokens; repeated
  content widths via `contentMaxWidth`. Scaled one-off sizes use
  `Math.round(N * Theme.uiScale)` only when no token fits.

`ThemeHelper` (C++) mirrors OS accessibility hints: reduced motion,
high contrast, RTL, and the OS font scale (live, via `fontChanged`).
There is intentionally no light theme and no in-app override for these;
the dark palette is the product identity. High contrast adapts borders,
secondary text, scrims and the focus ring — surfaces and accent stay
fixed and still pass contrast on dark (see the measured comments in
`Theme.qml`).

## Components before bespoke styling

Pages compose pages-level layout only; controls are shared components
in `components/` (all built on `QtQuick.Templates`, never
`QtQuick.Controls`):

| Need | Use |
|---|---|
| Buttons / icon buttons / fields / toggles | `AppButton` (variants incl. brand), `AppIconButton`, `AppTextField`, `AppSwitch`, `AppCheckBox`, `AppRadioButton` (new), `AppChip`, `AppComboBox`, `AppStepper` (new) |
| Badges / pills / status dots | `AppBadge` (`text`, `fillColor`, `labelColor`, `dotColor`, `badgeRadius`, paddings) |
| Section/eyebrow labels | `AppEyebrow`; taxonomy chip flows `TaxonomySection` |
| List-row fills (selected/hover/down/focus) | `RowButtonBackground` |
| Popup/menu/tooltip panels | `PopupPanel`; dialogs `DialogShell` (panel, scrim via `Overlay.modal`, focus trap) — do not re-declare dialog backgrounds |
| Empty/loading/error states | `PageState` (announces via `A11y`) |
| Settings rows/cards | `SettingsRow` / `SettingsCard` |

If you are copying a `Rectangle { radius…; color…; border… }` block or a
focus-ring ternary (`visualFocus ? Theme.focusRingColor : …`) a second
time, extract or reuse the component instead. Focus indication is a
2px white ring (3px in high contrast) on the control's own border;
selected and focused must not be the same visual (MediaCard: focused =
accent ring, selected = white ring + weight).

## Accessibility rules baked into the styling

- Every interactive element is a real focusable control
  (`Qt.StrongFocus`) with a visible focus ring — never a bare
  `MouseArea`/`Item`, never `NoFocus`, never `Accessible.ignored` on
  something clickable. Nested buttons inside buttons are forbidden;
  list rows that can contain actions use an exclusion zone instead.
- Headings that receive initial focus (`focus: true`) must show it:
  `font.underline: <id>.activeFocus`. Never force focus to an item that
  may be hidden (guard with the same visibility condition).
- State is never color alone: pair with weight, shape, icon, border or
  text (chip selected, switch position, combo checkmark, banner label).
- Disabled states change fill **and** border/text (muted on `overlay`),
  including for selected chips/combos — text must stay legible.
- Decorative images get `Accessible.ignored: true`; containers that
  name themselves in AT do not duplicate child texts into the tree.
- Dialogs wire `DialogShell` trap ends (`first/lastTrapItem` must be
  the actual first/last tab stops; initial focus via `firstFocusItem`
  should land on the first control, not the last).
- Reduced motion: all animation durations come from `Theme.anim*`;
  the busy indicator freezes and shows its label instead of spinning.
- RTL: layout mirrors via `LayoutMirroring` (Main.qml); directional
  icons (`chevron-back`/`forward`) flip automatically in `AppIcon`;
  manual `x` computations and horizontal gradients must flip
  explicitly on `ThemeHelper.systemRightToLeft`.

## When adding something new

1. Does a token/component above already say it? Use it.
2. New color/size/duration needed twice? Add the token to `Theme.qml`
   (with a measured-contrast comment if it carries text or borders).
3. New repeated recipe? Extract a component next to the existing
   `App*` ones and register it in `qt/CMakeLists.txt` (`STREMIO_QML_FILES`).
4. Run `bash qt/scripts/check-style.sh`, `just qt-format`, `just qt-lint`,
   `just qt-ci` before committing.
