pragma Singleton
pragma ComponentBehavior: Bound

import QtQuick
import Stremio

QtObject {
    id: theme

    // OS accessibility preferences (Qt 6.12 hints from Windows 11 / Wayland)
    readonly property bool highContrast: ThemeHelper.systemHighContrast
    readonly property bool reducedMotion: ThemeHelper.systemReducedMotion

    // Surface palette (single dark theme aligned with Stremio identity)
    readonly property color background: "#0b0a18"
    readonly property color backgroundGlow: "#161333"
    readonly property color backgroundElevated: "#121024"
    readonly property color surface: "#18152c"
    readonly property color surfaceHover: "#221e3b"
    readonly property color surfacePressed: "#2b274a"
    readonly property color modalBackground: "#110f22"
    readonly property color modalBorder: theme.highContrast ? "#ffa2a7bd" : "#1affffff"
    readonly property color railBackground: "#0b0a18"
    readonly property color controlBackground: "#201e36"
    readonly property color controlHover: "#2a2745"
    readonly property color searchBarBackground: theme.highContrast ? "#ff18152c" : "#1affffff"
    readonly property color searchBarFocused: theme.highContrast ? "#ff221e3b" : "#26ffffff"
    readonly property color settingsCardBackground: theme.highContrast ? "#ff18152c" : "#0effffff"
    readonly property color settingsCardBorder: theme.highContrast ? "#ff6e728c" : "#0dffffff"
    readonly property color settingsRowDivider: theme.highContrast ? "#ff6e728c" : "#12ffffff"
    readonly property color settingsControlBackground: theme.highContrast ? "#ff201e36" : "#16ffffff"
    readonly property color settingsControlHover: theme.highContrast ? "#ff2a2745" : "#22ffffff"
    readonly property color settingsSidebarActive: theme.highContrast ? "#ff18152c" : "#14ffffff"
    // Popup/menu glass: translucent tinted panels that sit over app content
    // like the settings cards/controls (opaque in high contrast). Text tokens
    // keep >= 4.5:1 against the composited fill over background/backgroundGlow.
    readonly property color popupBackgroundTop: theme.highContrast ? "#ff18152c" : "#f21c1838"
    readonly property color popupBackgroundBottom: theme.highContrast ? "#ff18152c" : "#f2141228"
    readonly property color popupBorder: theme.highContrast ? "#ffa2a7bd" : "#33ffffff"
    readonly property color popupDivider: theme.highContrast ? "#ff6e728c" : "#1affffff"

    // Control boundaries meet the WCAG 1.4.11 3:1 minimum against every
    // surface they sit on, in both modes (measured, see contrast check).
    readonly property color overlay: theme.highContrast ? "#ff181625" : "#12ffffff"
    readonly property color overlayHover: theme.highContrast ? "#ff221f34" : "#1cffffff"
    readonly property color overlayPressed: theme.highContrast ? "#ff2c2844" : "#28ffffff"
    readonly property color scrim: theme.highContrast ? "#ff000000" : "#b3000000"
    readonly property color panelScrim: theme.highContrast ? "#ff13111c" : "#d9161423"
    readonly property color border: theme.highContrast ? "#ff7d8199" : "#6b7194"
    // Subtle stays a distinct step below border in both modes (measured
    // >= 3.2:1 on surfaceHover, the lightest surface it sits on).
    readonly property color borderSubtle: theme.highContrast ? "#ff6e728c" : "#6a6f88"
    readonly property color borderStrong: theme.highContrast ? "#ffa2a7bd" : "#66ffffff"
    readonly property color avatarBorder: theme.highContrast ? "#ffa2a7bd" : "#26ffffff"
    readonly property int borderWidth: theme.highContrast ? 2 : 1
    readonly property color skeletonBase: theme.highContrast ? "#ff221e3b" : "#18152c"
    readonly property color skeletonHighlight: theme.highContrast ? "#ff322d54" : "#14ffffff"
    readonly property color skeletonGlassBase: theme.highContrast ? "#ff221e3b" : "#1affffff"
    readonly property color skeletonGlassHighlight: theme.highContrast ? "#ff322d54" : "#22ffffff"
    readonly property color skeletonGlassBorder: theme.highContrast ? "#ff6e728c" : "#14ffffff"

    // Image scrims: Theme.background at fixed alphas, used as gradient
    // stops under text over artwork. High contrast raises every floor
    // so text zones stay readable over bright backdrops.
    readonly property color imageScrimWeak: theme.highContrast ? "#80000000" : "#330c0b11"
    readonly property color imageScrimLow: theme.highContrast ? "#b3000000" : "#4d0c0b11"
    readonly property color imageScrimSoft: theme.highContrast ? "#cc000000" : "#660c0b11"
    readonly property color imageScrimMedium: theme.highContrast ? "#e6000000" : "#800c0b11"
    readonly property color imageScrimStrong: theme.highContrast ? "#ff000000" : "#b30c0b11"
    readonly property color imageScrimVeryStrong: theme.highContrast ? "#ff000000" : "#eb0c0b11"
    // MetaPreviewPane's vertical drawer gradient stops. Keep the artwork
    // readable behind the card while preserving text contrast.
    readonly property color previewScrimTop: theme.highContrast ? "#ff000000" : "#80151322"
    readonly property color previewScrimMiddle: theme.highContrast ? "#ff000000" : "#9913111c"
    readonly property color previewScrimBottom: theme.highContrast ? "#ff000000" : "#b30e0c18"

    // Brand & interactive colors. accentHover stays bright for text/icons
    // on dark surfaces; accentFillHover is the darker hover *fill* so
    // white text on it keeps >= 4.5:1.
    readonly property color accent: "#7b5bf5"
    readonly property color accentHover: "#8f73ff"
    readonly property color accentFillHover: "#6a48e0"
    readonly property color accentPressed: "#6444df"
    readonly property color accentSoft: theme.highContrast ? "#ff32275c" : "#337b5bf5"
    // Light accent for small text on accentSoft badges (>= 4.5:1 in both modes).
    readonly property color accentBright: "#a48cff"
    readonly property color facebookBlue: "#1464d2"
    readonly property color facebookBlueHover: "#1263d6"
    readonly property color redditOrange: "#ff4500"
    readonly property color redditOrangeHover: "#ff571a"
    // Apple sign-in fills (light surfaces with dark text).
    readonly property color appleFill: "#f0f1f6"
    readonly property color appleFillHover: "#ffffff"
    readonly property color appleFillPressed: "#d8dae3"

    // Text colors (muted tokens boosted to high contrast against surfaces)
    readonly property color textPrimary: "#f4f5f8"
    readonly property color textCardTitle: theme.highContrast ? "#f4f5f8" : "#dcdbe8"
    readonly property color textSecondary: theme.highContrast ? "#d9dce8" : "#a8abbe"
    readonly property color textMuted: theme.highContrast ? "#b6bacd" : "#9398ad"
    readonly property color textOnAccent: "#ffffff"
    readonly property color textOnLight: "#0c0b11"

    // Accessibility & semantic states. White stays distinct from the
    // accent fill of primary buttons and checked checkboxes (an accent
    // ring would blend into them); high contrast keeps the wider ring.
    // danger/success stay bright for text on dark; the *Fill variants are
    // dark enough for white text/icons on top of them.
    readonly property color focusRingColor: "#FFFFFF"
    readonly property int focusRingWidth: theme.highContrast ? 3 : 2
    readonly property color focusRing: theme.focusRingColor
    readonly property color success: "#22b365"
    readonly property color successFill: "#157347"
    // Hover/pressed fills keep white glyphs at >= 3:1 (non-text) and
    // >= 4.5:1 when pressed (measured).
    readonly property color successFillHover: "#1d9956"
    readonly property color successFillPressed: "#157347"
    readonly property color warning: "#f6c700"
    readonly property color warningBorder: theme.highContrast ? "#fff6c700" : "#4df6c700"
    readonly property color danger: "#e5484d"
    readonly property color dangerFill: "#c92f36"
    readonly property color dangerFillHover: "#d13438"
    readonly property color dangerFillPressed: "#b93136"
    readonly property color info: "#3b82f6"
    readonly property color imdbYellow: "#f5c518"
    readonly property color playerBackdrop: "#000000"
    readonly property color playerScrimTop: theme.highContrast ? "#ff000000" : "#cc000000"
    readonly property color playerScrimTopMid: theme.highContrast ? "#d9000000" : "#66000000"
    readonly property color playerScrimBottomMid: theme.highContrast ? "#d9000000" : "#80000000"
    readonly property color playerScrimBottom: theme.highContrast ? "#ff000000" : "#d9000000"
    readonly property color playerBufferBar: "#66a8abbe"
    readonly property color playerChapterTick: theme.highContrast ? "#ffffffff" : "#d9f4f5f8"
    readonly property color playerSkipIntro: theme.highContrast ? "#ff60a5fa" : "#b33b82f6"
    readonly property color playerSkipRecap: theme.highContrast ? "#fffbbf24" : "#b3f59e0b"
    readonly property color playerSkipCredits: theme.highContrast ? "#ff34d399" : "#b310b981"
    readonly property color playerSkipPreview: theme.highContrast ? "#ff22d3ee" : "#b306b6d4"
    readonly property color playerSkipDefault: theme.highContrast ? "#ffffffff" : "#b3a48cff"
    readonly property color playerSkipBorder: theme.highContrast ? "#ffffffff" : "#00000000"

    // Typography (modular scale). The in-app interface scale compounds
    // with the OS font scale so system text-size settings take effect.
    readonly property real uiScale: Math.max(0.75, Math.min(1.75, SettingsController.interfaceScale / 100.0))
                                    * ThemeHelper.systemFontScale
    readonly property string fontFamily: "Plus Jakarta Sans"
    readonly property int fontDisplay: Math.round(32 * uiScale)
    readonly property int fontH1: Math.round(26 * uiScale)
    readonly property int fontH2: Math.round(20 * uiScale)
    // Floors keep the ordering body >= caption >= micro at the composite
    // minimum scale (0.75 interface x 0.85 OS), where unfloored caption
    // would drop below micro.
    readonly property int fontBody: Math.max(11, Math.round(15 * uiScale))
    // Slightly larger body size for the preview pane's reading column
    // and taxonomy pills.
    readonly property int fontBodyLg: Math.max(12, Math.round(16 * uiScale))
    readonly property int fontCaption: Math.max(10, Math.round(13 * uiScale))
    readonly property int fontMicro: Math.max(10, Math.round(12 * uiScale))
    readonly property string fontMono: "monospace"
    // Letter tracking for eyebrow/section labels and display titles.
    readonly property real trackingEyebrow: 1.0
    readonly property real trackingDisplay: 3.0
    // Paragraph leading for wrapped body text (1.45x the font's own).
    readonly property real lineHeightBody: 1.45

    // Icon size scale (unscaled device-independent steps; button hit
    // areas are governed by touchTargetMin/control heights, not icons).
    readonly property int iconXs: 13
    readonly property int iconSm: 15
    readonly property int iconMd: 17
    readonly property int iconLg: 19
    readonly property int iconXl: 22
    readonly property int icon2xl: 26
    readonly property int icon3xl: 30
    readonly property int icon4xl: 38
    readonly property int icon5xl: 42

    // Spacing
    readonly property int spaceXxs: Math.round(4 * uiScale)
    readonly property int spaceXs: Math.round(7 * uiScale)
    readonly property int spaceSm: Math.round(9 * uiScale)
    readonly property int spaceMd: Math.round(13 * uiScale)
    readonly property int spaceLg: Math.round(18 * uiScale)
    readonly property int spaceXl: Math.round(26 * uiScale)
    readonly property int space2xl: Math.round(34 * uiScale)

    // Radii
    readonly property int radiusXs: 3
    readonly property int radiusSm: 6
    readonly property int radiusMd: 8
    readonly property int radiusLg: 14
    readonly property int radiusPill: 999

    // Layout metrics. Heights keep a 38px floor at the smallest offered
    // scale; card/drawer widths scale with the text they contain.
    readonly property int touchTargetMin: 38
    readonly property int badgeHeight: Math.max(23, Math.round(23 * uiScale))
    readonly property int dialogWidthSm: Math.round(400 * uiScale)
    readonly property int dialogWidthMd: Math.round(420 * uiScale)
    readonly property int dialogWidthLg: Math.round(540 * uiScale)
    readonly property int dialogWidthXl: Math.round(720 * uiScale)
    readonly property int dialogWidth2xl: Math.round(760 * uiScale)
    readonly property int dialogHeightLg: Math.round(640 * uiScale)
    readonly property int dialogHeightXl: Math.round(680 * uiScale)
    readonly property int contentMaxWidth: Math.round(780 * uiScale)
    readonly property int railWidth: Math.round(82 * uiScale)
    readonly property int titleBarHeight: Math.max(touchTargetMin, Math.round(38 * uiScale))
    readonly property int titleBarButtonWidth: Math.max(touchTargetMin, Math.round(46 * uiScale))
    readonly property int topBarHeight: Math.round(66 * uiScale)
    readonly property int controlHeight: Math.round(42 * uiScale)
    readonly property int controlHeightLg: Math.round(48 * uiScale)
    readonly property int heroButtonHeight: Math.max(touchTargetMin, Math.round(54 * uiScale))
    readonly property int heroIconButtonSize: Math.max(touchTargetMin, Math.round(54 * uiScale))
    readonly property int searchBarHeight: Math.max(touchTargetMin, Math.round(44 * uiScale))
    readonly property int searchBarWidth: Math.round(495 * uiScale)
    readonly property int controlHeightMin: Math.max(touchTargetMin, controlHeight)
    readonly property int controlHeightLgMin: Math.max(touchTargetMin, controlHeightLg)
    readonly property int cardWidth: Math.round(168 * uiScale)
    readonly property int cardPosterHeight: Math.round(248 * uiScale)
    readonly property int cardLandscapeWidth: Math.round(286 * uiScale)
    readonly property int cardLandscapeHeight: Math.round(170 * uiScale)
    readonly property int cardSquareHeight: Math.round(178 * uiScale)
    readonly property int previewDrawerWidth: Math.round(480 * uiScale)
    readonly property int detailsStreamsWidth: Math.round(380 * uiScale)

    // Motion (durations collapse to 0 when the OS requests reduced motion)
    readonly property int animFast: theme.reducedMotion ? 0 : 120
    readonly property int animNormal: theme.reducedMotion ? 0 : 200
    readonly property int animSlow: theme.reducedMotion ? 0 : 450
    // Busy-indicator rotation; still gated by Theme.reducedMotion (the
    // indicator stops rather than rotating at 0ms loops).
    readonly property int animBusy: theme.reducedMotion ? 0 : 900
    // Skeleton shimmer sweep duration; stops under reduced motion.
    readonly property int animSkeleton: theme.reducedMotion ? 0 : 1400
}
