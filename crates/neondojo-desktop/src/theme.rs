//! NeonDojo design system: interface palettes, semantic error severities,
//! sRGB `color-mix` derivation, typography scale, tabular numerals, and
//! `gpui-kit` theme projection.
//!
//! Board artwork colors remain completely
//! decoupled from interface palettes.

use gpui_kit::{
    App, Background, BoxShadow, FontFeatures, FontWeight, Global, Hsla, Pixels, SharedString,
    Styled, WindowAppearance,
    component::theme::{Theme, ThemeMode as GpuiThemeMode},
    linear_color_stop, linear_gradient, point, px, rgb, rgba,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Exact typography scale matching `docs/typography.md`.
pub const FONT_SIZE_PAGE: f32 = 24.0;
pub const FONT_SIZE_DIALOG: f32 = 20.0;
pub const FONT_SIZE_QUESTION: f32 = 18.0;
pub const FONT_SIZE_SUBJECT: f32 = 16.0;
pub const FONT_SIZE_PANEL: f32 = 14.0;
pub const FONT_SIZE_BODY: f32 = 13.0;
pub const FONT_SIZE_CONTROL: f32 = 13.0;
pub const FONT_SIZE_LABEL: f32 = 12.0;
pub const FONT_SIZE_TABLE: f32 = 12.0;
pub const FONT_SIZE_TABLE_HEADING: f32 = 11.0;
pub const FONT_SIZE_META: f32 = 11.0;
pub const FONT_SIZE_MICRO: f32 = 10.0;
/// Score numerals on the Play scoreboard's flip tiles.
pub const FONT_SIZE_SCOREBOARD: f32 = 34.0;

/// Height of buttons, icon buttons and choice groups that share a row.
pub const CONTROL_HEIGHT: f32 = 32.0;
/// Height of controls in dense panes such as the move history.
pub const CONTROL_HEIGHT_SMALL: f32 = 24.0;
/// Dense board navigation icon button height in desktop Analysis.
pub const DENSE_BOARD_NAV_BUTTON_SIZE: f32 = 26.0;
/// Minimum hit target for dense table selection checkboxes.
pub const TABLE_CHECKBOX_TARGET_SIZE: f32 = 28.0;

/// Shared system font stacks (macOS resolves `.SystemUIFont` to SF Pro).
pub const FONT_UI_FAMILY: &str = ".SystemUIFont";
#[cfg(target_os = "macos")]
pub const FONT_MONO_FAMILY: &str = "SF Mono";
#[cfg(not(target_os = "macos"))]
pub const FONT_MONO_FAMILY: &str = "Menlo";

/// User-selectable interface palette family.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NeonPaletteId {
    #[default]
    Graphite,
    Club,
    Paper,
    Ocean,
    Leonie,
}

impl NeonPaletteId {
    pub const ALL: &'static [Self] = &[
        Self::Graphite,
        Self::Club,
        Self::Paper,
        Self::Ocean,
        Self::Leonie,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Graphite => "graphite",
            Self::Club => "club",
            Self::Paper => "paper",
            Self::Ocean => "ocean",
            Self::Leonie => "leonie",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Graphite => "Graphite",
            Self::Club => "Club",
            Self::Paper => "Paper",
            Self::Ocean => "Ocean",
            Self::Leonie => "Leonie",
        }
    }

    pub fn parse_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "club" => Self::Club,
            "paper" => Self::Paper,
            "ocean" => Self::Ocean,
            "leonie" => Self::Leonie,
            _ => Self::Graphite,
        }
    }
}

/// User display mode preference (`light`, `dark`, or `system`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemeMode {
    pub const ALL: &'static [Self] = &[Self::Light, Self::Dark, Self::System];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::System => "System",
        }
    }

    pub fn parse_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }

    pub const fn resolve(self, system_dark: bool) -> ResolvedMode {
        match self {
            Self::Light => ResolvedMode::Light,
            Self::Dark => ResolvedMode::Dark,
            Self::System => {
                if system_dark {
                    ResolvedMode::Dark
                } else {
                    ResolvedMode::Light
                }
            }
        }
    }
}

/// Concrete light or dark mode after resolving `ThemeMode::System`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResolvedMode {
    #[default]
    Light,
    Dark,
}

impl ResolvedMode {
    pub const ALL: &'static [Self] = &[Self::Light, Self::Dark];

    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    pub fn from_window_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::Light,
        }
    }
}

/// Move / cube error severity grades matching `base.css` and `desktop-analysis.css`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SeverityLevel {
    None,
    Best,
    Doubtful,
    Bad,
    Blunder,
    VeryBad,
}

/// Exact sRGB hex triplet used both for GPUI color construction and WCAG
/// contrast auditing without floating-point HSL round-trip drift.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RgbHex(pub u32);

impl RgbHex {
    pub const fn channels(self) -> (u8, u8, u8) {
        (
            ((self.0 >> 16) & 0xff) as u8,
            ((self.0 >> 8) & 0xff) as u8,
            (self.0 & 0xff) as u8,
        )
    }

    pub fn to_hsla(self) -> Hsla {
        rgb(self.0).into()
    }

    /// sRGB linear interpolation matching CSS `color-mix(in srgb, self weight, other)`.
    pub fn mix_srgb(self, weight: f32, other: Self) -> Self {
        let w = weight.clamp(0.0, 1.0);
        let (r1, g1, b1) = self.channels();
        let (r2, g2, b2) = other.channels();
        let blend = |a: u8, b: u8| -> u8 {
            ((a as f32 * w) + (b as f32 * (1.0 - w)))
                .round()
                .clamp(0.0, 255.0) as u8
        };
        let r = blend(r1, r2) as u32;
        let g = blend(g1, g2) as u32;
        let b = blend(b1, b2) as u32;
        Self((r << 16) | (g << 8) | b)
    }

    /// Perceptual OKLab linear interpolation between `self` (weight `w`) and `other` (`1 - w`),
    /// avoiding muddy desaturated midpoints when blending tinted neutrals with warm/cool stops.
    pub fn mix_oklab(self, weight: f32, other: Self) -> Self {
        let w = f64::from(weight.clamp(0.0, 1.0));
        let to_oklab = |hex: Self| -> (f64, f64, f64) {
            let (r, g, b) = hex.channels();
            let lin = |ch: u8| {
                let c = f64::from(ch) / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            let (rl, gl, bl) = (lin(r), lin(g), lin(b));
            let l = (0.4122214708 * rl + 0.5363325363 * gl + 0.0514459929 * bl).cbrt();
            let m = (0.2119034982 * rl + 0.6806995451 * gl + 0.1073969566 * bl).cbrt();
            let s = (0.0883024619 * rl + 0.2817188376 * gl + 0.6299787005 * bl).cbrt();
            (
                0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
                1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
                0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
            )
        };
        let (l1, a1, b1) = to_oklab(self);
        let (l2, a2, b2) = to_oklab(other);
        let l_mix = l1 * w + l2 * (1.0 - w);
        let a_mix = a1 * w + a2 * (1.0 - w);
        let b_mix = b1 * w + b2 * (1.0 - w);

        let l_ = (l_mix + 0.3963377774 * a_mix + 0.2158037573 * b_mix).powi(3);
        let m_ = (l_mix - 0.1055613458 * a_mix - 0.0638541728 * b_mix).powi(3);
        let s_ = (l_mix - 0.0894841775 * a_mix - 1.2914855480 * b_mix).powi(3);

        let rl = 4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_;
        let gl = -1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_;
        let bl = -0.0041960863 * l_ - 0.7034186147 * m_ + 1.7076147010 * s_;

        let encode = |c: f64| -> u32 {
            let clamped = c.clamp(0.0, 1.0);
            let srgb = if clamped <= 0.0031308 {
                clamped * 12.92
            } else {
                1.055 * clamped.powf(1.0 / 2.4) - 0.055
            };
            (srgb * 255.0).round().clamp(0.0, 255.0) as u32
        };
        Self((encode(rl) << 16) | (encode(gl) << 8) | encode(bl))
    }

    /// WCAG 2.1 relative luminance (`Y`).
    pub fn relative_luminance(self) -> f64 {
        let (r, g, b) = self.channels();
        let linear = |channel: u8| {
            let c = f64::from(channel) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    /// WCAG 2.1 contrast ratio between two opaque colors (`1.0 ..= 21.0`).
    pub fn contrast_ratio(self, other: Self) -> f64 {
        let a = self.relative_luminance();
        let b = other.relative_luminance();
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

/// Complete resolved NeonDojo color palette.
///
/// Passed explicitly (`&NeonPalette`) to scoped previews such as
/// `Settings → Appearance` so an unapplied draft palette renders accurately
/// inside an active window using a different global palette.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NeonPalette {
    pub id: NeonPaletteId,
    pub mode: ResolvedMode,

    // Raw sRGB hexes retained for exact WCAG contrast checks.
    pub bg_hex: RgbHex,
    pub surface_hex: RgbHex,
    pub surface_alt_hex: RgbHex,
    pub text_hex: RgbHex,
    pub muted_hex: RgbHex,
    pub border_hex: RgbHex,
    pub control_border_hex: RgbHex,
    pub accent_hex: RgbHex,
    pub accent_hover_hex: RgbHex,
    pub accent_text_hex: RgbHex,
    pub selected_hex: RgbHex,
    pub danger_button_hex: RgbHex,
    pub danger_button_text_hex: RgbHex,
    pub danger_button_hover_hex: RgbHex,

    // Palette-specific tokens
    pub bg: Hsla,
    pub surface: Hsla,
    pub surface_alt: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub border: Hsla,
    pub control_border: Hsla,
    pub accent: Hsla,
    pub selected: Hsla,

    // Mode-scoped semantic tokens (stable across palettes)
    pub accent_text: Hsla,
    pub info_text: Hsla,
    pub success_text: Hsla,
    pub success_bg: Hsla,
    pub warning_text: Hsla,
    pub warning_bg: Hsla,
    pub bad_text: Hsla,
    pub bad_bg: Hsla,
    pub danger_text: Hsla,
    pub danger_bg: Hsla,
    pub danger_button: Hsla,
    pub danger_button_text: Hsla,
    pub danger_button_hover: Hsla,
    pub overlay: Hsla,
    pub shadow: Hsla,

    // Derived sRGB color-mix tokens
    pub accent_hover: Hsla,
    pub border_strong: Hsla,
    pub danger_border: Hsla,
    pub compact_disabled: Hsla,

    // Subtle elevation & semantic pill hairline tokens
    pub surface_highlight: Hsla,
    pub success_border: Hsla,
    pub warning_border: Hsla,
    pub bad_border: Hsla,
    pub danger_pill_border: Hsla,
}

impl NeonPalette {
    /// Resolves one of the 10 approved NeonDojo palettes (5 families × Light/Dark).
    pub fn resolve(id: NeonPaletteId, mode: ResolvedMode) -> Self {
        let (
            bg_hex,
            surface_hex,
            surface_alt_hex,
            text_hex,
            muted_hex,
            border_hex,
            control_border_hex,
            accent_hex,
            selected_hex,
        ) = match (id, mode) {
            (NeonPaletteId::Graphite, ResolvedMode::Light) => (
                RgbHex(0xedeff2),
                RgbHex(0xffffff),
                RgbHex(0xf2f4f7),
                RgbHex(0x1e242c),
                RgbHex(0x586270),
                RgbHex(0xd8dde4),
                RgbHex(0x7a8594),
                RgbHex(0x2e58c4),
                RgbHex(0xe8eefc),
            ),
            (NeonPaletteId::Graphite, ResolvedMode::Dark) => (
                RgbHex(0x15171b),
                RgbHex(0x1f232a),
                RgbHex(0x282d36),
                RgbHex(0xe8ecf2),
                RgbHex(0xa9b1be),
                RgbHex(0x363c47),
                RgbHex(0x828c9c),
                RgbHex(0x90b2ff),
                RgbHex(0x283650),
            ),
            (NeonPaletteId::Club, ResolvedMode::Light) => (
                RgbHex(0xeaf0eb),
                RgbHex(0xfbfdf9),
                RgbHex(0xeef4ed),
                RgbHex(0x22332c),
                RgbHex(0x50675a),
                RgbHex(0xd2dfd2),
                RgbHex(0x738879),
                RgbHex(0x2d644a),
                RgbHex(0xe0eee2),
            ),
            (NeonPaletteId::Club, ResolvedMode::Dark) => (
                RgbHex(0x131c18),
                RgbHex(0x1c2922),
                RgbHex(0x24342c),
                RgbHex(0xe4ede6),
                RgbHex(0xa8bcb0),
                RgbHex(0x384c40),
                RgbHex(0x7a9685),
                RgbHex(0x92d2ad),
                RgbHex(0x284134),
            ),
            (NeonPaletteId::Paper, ResolvedMode::Light) => (
                RgbHex(0xeee8df),
                RgbHex(0xfffcf6),
                RgbHex(0xf4ede3),
                RgbHex(0x342b29),
                RgbHex(0x6f615d),
                RgbHex(0xddd2c4),
                RgbHex(0x887970),
                RgbHex(0x754e8c),
                RgbHex(0xeee3f2),
            ),
            (NeonPaletteId::Paper, ResolvedMode::Dark) => (
                RgbHex(0x1c1816),
                RgbHex(0x28221f),
                RgbHex(0x322b27),
                RgbHex(0xf0e7dc),
                RgbHex(0xc2b1a4),
                RgbHex(0x4c423b),
                RgbHex(0x98887c),
                RgbHex(0xd0a8e8),
                RgbHex(0x413046),
            ),
            (NeonPaletteId::Ocean, ResolvedMode::Light) => (
                RgbHex(0xe6eff8),
                RgbHex(0xf8fbff),
                RgbHex(0xecf3fb),
                RgbHex(0x162d47),
                RgbHex(0x49637e),
                RgbHex(0xc9daec),
                RgbHex(0x64819e),
                RgbHex(0x1b5da6),
                RgbHex(0xdbeaf9),
            ),
            (NeonPaletteId::Ocean, ResolvedMode::Dark) => (
                RgbHex(0x0f1a2b),
                RgbHex(0x17273f),
                RgbHex(0x203452),
                RgbHex(0xe5f0fc),
                RgbHex(0xa5bdd9),
                RgbHex(0x2f496c),
                RgbHex(0x7599bf),
                RgbHex(0x80c0ff),
                RgbHex(0x223e63),
            ),
            (NeonPaletteId::Leonie, ResolvedMode::Light) => (
                RgbHex(0xf5e8f0),
                RgbHex(0xfff8fc),
                RgbHex(0xf7edf3),
                RgbHex(0x3f2037),
                RgbHex(0x745068),
                RgbHex(0xe4cade),
                RgbHex(0x906584),
                RgbHex(0x8c2e6b),
                RgbHex(0xf0d9e8),
            ),
            (NeonPaletteId::Leonie, ResolvedMode::Dark) => (
                RgbHex(0x1c121d),
                RgbHex(0x2b1b2c),
                RgbHex(0x382439),
                RgbHex(0xfbeaf5),
                RgbHex(0xd2b0c7),
                RgbHex(0x563954),
                RgbHex(0xa47c9b),
                RgbHex(0xf2a0ce),
                RgbHex(0x4f2d4b),
            ),
        };

        let accent_text_hex = match mode {
            ResolvedMode::Light => RgbHex(0xffffff),
            // Palette-matched deep ink keeps >= 8.5:1 contrast while honoring warm/cool/plum hues.
            ResolvedMode::Dark => bg_hex,
        };

        let (
            info_text_hex,
            success_text_hex,
            success_bg_hex,
            warning_text_hex,
            warning_bg_hex,
            bad_text_hex,
            bad_bg_hex,
            danger_text_hex,
            danger_bg_hex,
            overlay,
            shadow,
        ) = match mode {
            ResolvedMode::Light => (
                RgbHex(0x2e58c4),
                RgbHex(0x25633c),
                RgbHex(0xe3f2e7),
                RgbHex(0x805d13),
                RgbHex(0xfff0cb),
                RgbHex(0x94451f),
                RgbHex(0xffe6d1),
                RgbHex(0xa13428),
                RgbHex(0xf8ddd8),
                rgba(0x10182099).into(),
                rgba(0x1018201c).into(),
            ),
            ResolvedMode::Dark => (
                RgbHex(0x90b2ff),
                RgbHex(0x99d9ac),
                RgbHex(0x20392a),
                RgbHex(0xedcc7a),
                RgbHex(0x40351d),
                RgbHex(0xffc294),
                RgbHex(0x482f20),
                RgbHex(0xffb4a7),
                RgbHex(0x452a29),
                rgba(0x080c12b3).into(),
                rgba(0x00000066).into(),
            ),
        };

        let danger_button_hex = match mode {
            ResolvedMode::Light => RgbHex(0xa13428),
            // Raised for dark surfaces so button vs bg/surface >= 3.0:1 (SC 1.4.11)
            // while white text on danger_button remains >= 4.5:1 (SC 1.4.3).
            ResolvedMode::Dark => RgbHex(0xd14334),
        };
        let danger_button_text_hex = RgbHex(0xffffff);
        let danger_button_hover_hex = match mode {
            ResolvedMode::Light => danger_button_hex.mix_srgb(0.82, text_hex),
            ResolvedMode::Dark => danger_button_hex.mix_srgb(0.84, bg_hex),
        };

        let accent_hover_hex = match mode {
            ResolvedMode::Light => accent_hex.mix_srgb(0.78, text_hex),
            ResolvedMode::Dark => accent_hex.mix_srgb(0.76, RgbHex(0xffffff)),
        };
        let border_strong_hex = muted_hex.mix_srgb(0.55, border_hex);
        let danger_border_hex = danger_text_hex.mix_srgb(0.45, control_border_hex);
        let compact_disabled_hex = muted_hex.mix_srgb(0.85, surface_hex);
        let surface_highlight_hex = match mode {
            ResolvedMode::Light => RgbHex(0xffffff),
            ResolvedMode::Dark => border_hex.mix_srgb(0.72, text_hex),
        };
        let pill_border_alpha = match mode {
            ResolvedMode::Light => 0.26,
            ResolvedMode::Dark => 0.30,
        };
        let pill_border = |fg: RgbHex| -> Hsla {
            let mut c = fg.to_hsla();
            c.a = pill_border_alpha;
            c
        };

        Self {
            id,
            mode,
            bg_hex,
            surface_hex,
            surface_alt_hex,
            text_hex,
            muted_hex,
            border_hex,
            control_border_hex,
            accent_hex,
            accent_hover_hex,
            accent_text_hex,
            selected_hex,
            danger_button_hex,
            danger_button_text_hex,
            danger_button_hover_hex,
            bg: bg_hex.to_hsla(),
            surface: surface_hex.to_hsla(),
            surface_alt: surface_alt_hex.to_hsla(),
            text: text_hex.to_hsla(),
            muted: muted_hex.to_hsla(),
            border: border_hex.to_hsla(),
            control_border: control_border_hex.to_hsla(),
            accent: accent_hex.to_hsla(),
            selected: selected_hex.to_hsla(),
            accent_text: accent_text_hex.to_hsla(),
            info_text: info_text_hex.to_hsla(),
            success_text: success_text_hex.to_hsla(),
            success_bg: success_bg_hex.to_hsla(),
            warning_text: warning_text_hex.to_hsla(),
            warning_bg: warning_bg_hex.to_hsla(),
            bad_text: bad_text_hex.to_hsla(),
            bad_bg: bad_bg_hex.to_hsla(),
            danger_text: danger_text_hex.to_hsla(),
            danger_bg: danger_bg_hex.to_hsla(),
            danger_button: danger_button_hex.to_hsla(),
            danger_button_text: danger_button_text_hex.to_hsla(),
            danger_button_hover: danger_button_hover_hex.to_hsla(),
            overlay,
            shadow,
            accent_hover: accent_hover_hex.to_hsla(),
            border_strong: border_strong_hex.to_hsla(),
            danger_border: danger_border_hex.to_hsla(),
            compact_disabled: compact_disabled_hex.to_hsla(),
            surface_highlight: surface_highlight_hex.to_hsla(),
            success_border: pill_border(success_text_hex),
            warning_border: pill_border(warning_text_hex),
            bad_border: pill_border(bad_text_hex),
            danger_pill_border: pill_border(danger_text_hex),
        }
    }

    /// Subtle top-to-bottom atmospheric wash for the main app shell canvas.
    pub fn canvas_bg(&self) -> Background {
        let (top, bottom) = match self.mode {
            ResolvedMode::Light => (
                self.bg_hex.mix_srgb(0.66, self.surface_hex).to_hsla(),
                self.bg_hex.mix_srgb(0.84, self.border_hex).to_hsla(),
            ),
            ResolvedMode::Dark => (
                self.bg_hex.mix_srgb(0.72, self.surface_hex).to_hsla(),
                self.bg_hex.mix_srgb(0.84, RgbHex(0x000000)).to_hsla(),
            ),
        };
        linear_gradient(
            180.0,
            linear_color_stop(top, 0.0),
            linear_color_stop(bottom, 1.0),
        )
    }

    /// Gentle vertical sheen for the top navigation/header bar.
    pub fn header_bg(&self) -> Background {
        let (top, bottom) = match self.mode {
            ResolvedMode::Light => (
                self.surface,
                self.surface_hex
                    .mix_srgb(0.55, self.surface_alt_hex)
                    .to_hsla(),
            ),
            ResolvedMode::Dark => (
                self.surface_hex
                    .mix_srgb(0.68, self.surface_alt_hex)
                    .to_hsla(),
                self.surface,
            ),
        };
        linear_gradient(
            180.0,
            linear_color_stop(top, 0.0),
            linear_color_stop(bottom, 1.0),
        )
    }

    /// Grounded vertical wash for the bottom status bar.
    pub fn footer_bg(&self) -> Background {
        let (top, bottom) = match self.mode {
            ResolvedMode::Light => (
                self.bg_hex.mix_srgb(0.55, self.surface_alt_hex).to_hsla(),
                self.bg_hex.mix_srgb(0.86, self.border_hex).to_hsla(),
            ),
            ResolvedMode::Dark => (
                self.bg_hex.mix_srgb(0.62, self.surface_hex).to_hsla(),
                self.bg_hex.mix_srgb(0.88, RgbHex(0x000000)).to_hsla(),
            ),
        };
        linear_gradient(
            180.0,
            linear_color_stop(top, 0.0),
            linear_color_stop(bottom, 1.0),
        )
    }

    /// Subtle top-to-bottom sheen for primary accent buttons.
    pub fn primary_button_bg(&self) -> Background {
        let (top, bottom) = match self.mode {
            ResolvedMode::Light => (
                self.accent_hex.mix_srgb(0.90, RgbHex(0xffffff)).to_hsla(),
                self.accent_hex.mix_srgb(0.92, self.text_hex).to_hsla(),
            ),
            ResolvedMode::Dark => (
                self.accent_hex.mix_srgb(0.90, RgbHex(0xffffff)).to_hsla(),
                self.accent_hex.mix_srgb(0.90, self.bg_hex).to_hsla(),
            ),
        };
        linear_gradient(
            180.0,
            linear_color_stop(top, 0.0),
            linear_color_stop(bottom, 1.0),
        )
    }

    /// Subtle top-to-bottom sheen for hovered primary accent buttons.
    pub fn primary_button_hover_bg(&self) -> Background {
        let (top, bottom) = match self.mode {
            ResolvedMode::Light => (
                self.accent_hover_hex
                    .mix_srgb(0.92, RgbHex(0xffffff))
                    .to_hsla(),
                self.accent_hover_hex
                    .mix_srgb(0.90, self.text_hex)
                    .to_hsla(),
            ),
            ResolvedMode::Dark => (
                self.accent_hover_hex
                    .mix_srgb(0.92, RgbHex(0xffffff))
                    .to_hsla(),
                self.accent_hover_hex.mix_srgb(0.90, self.bg_hex).to_hsla(),
            ),
        };
        linear_gradient(
            180.0,
            linear_color_stop(top, 0.0),
            linear_color_stop(bottom, 1.0),
        )
    }

    /// Directional left-to-right fade for selected table/list rows so emphasis
    /// anchors near the leading column without overwhelming wide numeric rows.
    pub fn selected_row_bg(&self) -> Background {
        let right = self.selected_hex.mix_srgb(0.58, self.surface_hex).to_hsla();
        linear_gradient(
            90.0,
            linear_color_stop(self.selected, 0.0),
            linear_color_stop(right, 1.0),
        )
    }

    /// Subtle elevation shadow for workspace cards and floating surfaces.
    pub fn card_shadow(&self) -> Vec<BoxShadow> {
        match self.mode {
            ResolvedMode::Light => vec![BoxShadow {
                color: self.shadow,
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
                inset: false,
            }],
            ResolvedMode::Dark => vec![
                BoxShadow {
                    color: self.shadow,
                    offset: point(px(0.0), px(2.0)),
                    blur_radius: px(6.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
                BoxShadow {
                    color: self.surface_highlight.opacity(0.32),
                    offset: point(px(0.0), px(1.0)),
                    blur_radius: px(0.0),
                    spread_radius: px(0.0),
                    inset: true,
                },
            ],
        }
    }

    /// Returns the subtle translucent hairline border matching a semantic severity level.
    pub fn severity_border(&self, severity: SeverityLevel) -> Hsla {
        match severity {
            SeverityLevel::None => self.border,
            SeverityLevel::Best => self.success_border,
            SeverityLevel::Doubtful => self.warning_border,
            SeverityLevel::Bad => self.bad_border,
            SeverityLevel::Blunder | SeverityLevel::VeryBad => self.danger_pill_border,
        }
    }

    /// Returns `(foreground, background)` for an analysis severity grade.
    pub fn severity_colors(&self, severity: SeverityLevel) -> (Hsla, Hsla) {
        match severity {
            SeverityLevel::None => (self.muted, self.surface),
            SeverityLevel::Best => (self.success_text, self.success_bg),
            SeverityLevel::Doubtful => (self.warning_text, self.warning_bg),
            SeverityLevel::Bad => (self.bad_text, self.bad_bg),
            SeverityLevel::Blunder | SeverityLevel::VeryBad => (self.danger_text, self.danger_bg),
        }
    }

    /// Resolves `(background, foreground)` sRGB hex colors on a diverging
    /// equity heatmap scale for normalized `intensity` in `-1.0..=1.0`.
    ///
    /// - `-1.0`: strongly below mean (warm coral-crimson)
    /// - `0.0`: neutral at mean (`surface_alt` / `text` of the active palette)
    /// - `+1.0`: strongly above mean (rich emerald-teal)
    ///
    /// Every stop and interpolated point maintains >= 5.5:1 WCAG AA text
    /// contrast across the NeonDojo palettes without flipping text polarity.
    pub fn equity_heatmap_hex(&self, intensity: f32) -> (RgbHex, RgbHex) {
        let t = if intensity.is_finite() {
            intensity.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let stops: [(f32, RgbHex, RgbHex); 9] = match self.mode {
            ResolvedMode::Light => [
                (-1.00, RgbHex(0xe87d72), RgbHex(0x47110d)),
                (-0.80, RgbHex(0xf1a372), RgbHex(0x4d1d0b)),
                (-0.55, RgbHex(0xf7cb8b), RgbHex(0x522b08)),
                (-0.25, RgbHex(0xfbead0), RgbHex(0x5c3b0e)),
                (0.00, self.surface_alt_hex, self.text_hex),
                (0.25, RgbHex(0xd8f0df), RgbHex(0x16462b)),
                (0.55, RgbHex(0x9fdcb4), RgbHex(0x103b23)),
                (0.80, RgbHex(0x6ac88e), RgbHex(0x0b301c)),
                (1.00, RgbHex(0x45b574), RgbHex(0x072716)),
            ],
            ResolvedMode::Dark => [
                (-1.00, RgbHex(0xa3322e), RgbHex(0xffedea)),
                (-0.80, RgbHex(0x823523), RgbHex(0xffe6dc)),
                (-0.55, RgbHex(0x614120), RgbHex(0xfae3c0)),
                (-0.25, RgbHex(0x3f3422), RgbHex(0xf2deb8)),
                (0.00, self.surface_alt_hex, self.text_hex),
                (0.25, RgbHex(0x1f3b2d), RgbHex(0xcbead6)),
                (0.55, RgbHex(0x1c5138), RgbHex(0xdaf7e5)),
                (0.80, RgbHex(0x196442), RgbHex(0xe8fdf0)),
                (1.00, RgbHex(0x167349), RgbHex(0xf4fff8)),
            ],
        };
        for pair in stops.windows(2) {
            let (t0, bg0, fg0) = pair[0];
            let (t1, bg1, fg1) = pair[1];
            if t <= t1 {
                let w = if t1 > t0 { (t - t0) / (t1 - t0) } else { 0.0 };
                return (bg1.mix_oklab(w, bg0), fg1.mix_oklab(w, fg0));
            }
        }
        let (_, bg, fg) = stops[stops.len() - 1];
        (bg, fg)
    }

    /// Returns `(background, foreground)` GPUI `Hsla` colors on the diverging
    /// equity heatmap scale for normalized `intensity` in `-1.0..=1.0`.
    pub fn equity_heatmap_colors(&self, intensity: f32) -> (Hsla, Hsla) {
        let (bg, fg) = self.equity_heatmap_hex(intensity);
        (bg.to_hsla(), fg.to_hsla())
    }

    /// Projects this palette onto `gpui-kit`'s global `Theme` so standard
    /// components (`Button`, `Input`, `Dialog`, `Popover`, `Table`, `Tooltip`,
    /// scrollbars, and resize handles) inherit NeonDojo's exact colors.
    pub fn apply_to_gpui_theme(&self, cx: &mut App) {
        let gpui_mode = match self.mode {
            ResolvedMode::Light => GpuiThemeMode::Light,
            ResolvedMode::Dark => GpuiThemeMode::Dark,
        };
        if Theme::global(cx).mode != gpui_mode {
            Theme::change(gpui_mode, None, cx);
        }

        let p = *self;
        Theme::update(cx, |theme| {
            theme.font_family = SharedString::from(FONT_UI_FAMILY);
            theme.font_size = px(FONT_SIZE_BODY);
            theme.mono_font_family = SharedString::from(FONT_MONO_FAMILY);
            theme.mono_font_size = px(FONT_SIZE_CONTROL);
            theme.radius = px(6.0);
            theme.radius_lg = px(10.0);

            let c = &mut theme.colors;
            c.background = p.bg;
            c.foreground = p.text;
            c.muted = p.surface_alt;
            c.muted_foreground = p.muted;
            c.border = p.border;
            c.input = p.control_border;
            c.ring = p.accent;
            c.caret = p.accent;
            c.selection = p.selected;
            c.drag_border = p.accent;
            c.drop_target = p.selected;

            c.primary = p.accent;
            c.primary_foreground = p.accent_text;
            c.primary_hover = p.accent_hover;
            c.primary_active = p.accent_hover;

            c.secondary = p.surface;
            c.secondary_foreground = p.text;
            c.secondary_hover = p.selected;
            c.secondary_active = p.selected;

            c.accent = p.selected;
            c.accent_foreground = p.text;

            c.button = p.surface;
            c.button_foreground = p.text;
            c.button_hover = p.selected;
            c.button_active = p.selected;
            c.button_primary = p.accent;
            c.button_primary_foreground = p.accent_text;
            c.button_primary_hover = p.accent_hover;
            c.button_primary_active = p.accent_hover;
            c.button_secondary = p.surface_alt;
            c.button_secondary_foreground = p.text;
            c.button_secondary_hover = p.selected;
            c.button_secondary_active = p.selected;
            c.button_danger = p.danger_button;
            c.button_danger_foreground = p.danger_button_text;
            c.button_danger_hover = p.danger_button_hover;
            c.button_danger_active = p.danger_button_hover;
            c.button_info = p.accent;
            c.button_info_foreground = p.accent_text;
            c.button_info_hover = p.accent_hover;
            c.button_info_active = p.accent_hover;
            c.button_success = p.success_text;
            c.button_success_foreground = p.accent_text;
            c.button_success_hover = p.success_text;
            c.button_success_active = p.success_text;
            c.button_warning = p.warning_text;
            c.button_warning_foreground = p.accent_text;
            c.button_warning_hover = p.warning_text;
            c.button_warning_active = p.warning_text;

            // gpui-component semantic tokens: primary color is the saturated
            // semantic accent/foreground (used directly for Alert text and washed
            // via `mix_oklab(transparent, 0.04)` for Alert backgrounds);
            // `*_foreground` is the contrasting label drawn on solid fills.
            c.success = p.success_text;
            c.success_foreground = p.accent_text;
            c.success_hover = p.success_text;
            c.success_active = p.success_text;
            c.warning = p.warning_text;
            c.warning_foreground = p.accent_text;
            c.warning_hover = p.warning_text;
            c.warning_active = p.warning_text;
            c.danger = p.danger_text;
            c.danger_foreground = p.accent_text;
            c.danger_hover = p.danger_text;
            c.danger_active = p.danger_text;
            c.info = p.accent;
            c.info_foreground = p.accent_text;
            c.info_hover = p.accent_hover;
            c.info_active = p.accent_hover;

            c.popover = p.surface;
            c.popover_foreground = p.text;
            c.overlay = p.overlay;
            c.window_border = p.border;
            c.accordion = p.surface;
            c.skeleton = p.border;
            c.switch = p.control_border;
            c.switch_thumb = p.surface;
            c.slider_bar = p.accent;
            c.slider_thumb = p.surface;
            c.scrollbar = p.bg;
            c.scrollbar_thumb = p.control_border;
            c.scrollbar_thumb_hover = p.border_strong;

            c.chart_1 = p.accent;
            c.chart_2 = p.success_text;
            c.chart_3 = p.warning_text;
            c.chart_4 = p.bad_text;
            c.chart_5 = p.danger_text;
            c.chart_bullish = p.success_text;
            c.chart_bearish = p.danger_text;
            c.chart_grid = p.border;

            c.red = p.danger_text;
            c.red_light = p.danger_bg;
            c.green = p.success_text;
            c.green_light = p.success_bg;
            c.blue = p.accent;
            c.blue_light = p.selected;
            c.yellow = p.warning_text;
            c.yellow_light = p.warning_bg;
            c.magenta = p.bad_text;
            c.magenta_light = p.bad_bg;
            c.cyan = p.accent_hover;
            c.cyan_light = p.surface_alt;

            c.link = p.accent;
            c.link_hover = p.accent_hover;
            c.link_active = p.accent_hover;

            c.list = p.surface;
            c.list_head = p.surface_alt;
            c.list_even = p.surface;
            c.list_hover = p.surface_alt;
            c.list_active = p.selected;
            c.list_active_border = p.accent;
            c.list_highlight_foreground = p.accent;

            c.table = p.surface;
            c.table_head = p.surface_alt;
            c.table_head_foreground = p.muted;
            c.table_foot = p.surface_alt;
            c.table_foot_foreground = p.muted;
            c.table_even = p.surface;
            c.table_hover = p.surface_alt;
            c.table_active = p.selected;
            c.table_active_border = p.accent;
            c.table_row_border = p.border;

            c.sidebar = p.surface_alt;
            c.sidebar_foreground = p.text;
            c.sidebar_border = p.border;
            c.sidebar_accent = p.selected;
            c.sidebar_accent_foreground = p.accent;
            c.sidebar_primary = p.accent;
            c.sidebar_primary_foreground = p.accent_text;

            c.tab = p.surface;
            c.tab_bar = p.surface;
            c.tab_bar_segmented = p.surface_alt;
            c.tab_foreground = p.muted;
            c.tab_active = p.surface;
            c.tab_active_foreground = p.accent;

            c.title_bar = p.surface;
            c.title_bar_border = p.border;
            c.status_bar = p.bg;
            c.status_bar_border = p.border;
            c.progress_bar = p.accent;
            c.group_box = p.surface;
            c.group_box_foreground = p.text;
            c.description_list_label = p.surface_alt;
            c.description_list_label_foreground = p.muted;
        });
    }
}

/// Global NeonDojo appearance state stored in GPUI `App`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NeonTheme {
    pub palette_id: NeonPaletteId,
    pub mode: ThemeMode,
    pub resolved_mode: ResolvedMode,
    pub palette: NeonPalette,
}

impl Global for NeonTheme {}

impl NeonTheme {
    /// Initializes `NeonTheme` and projects it onto `gpui-kit`'s `Theme`.
    pub fn init(palette_id: NeonPaletteId, mode: ThemeMode, system_dark: bool, cx: &mut App) {
        let resolved_mode = mode.resolve(system_dark);
        let palette = NeonPalette::resolve(palette_id, resolved_mode);
        cx.set_global(Self {
            palette_id,
            mode,
            resolved_mode,
            palette,
        });
        palette.apply_to_gpui_theme(cx);
    }

    /// Updates palette/mode and syncs `gpui-kit`'s global `Theme` + windows.
    pub fn set(palette_id: NeonPaletteId, mode: ThemeMode, system_dark: bool, cx: &mut App) {
        Self::init(palette_id, mode, system_dark, cx);
    }

    /// Re-resolves the palette when macOS changes Light/Dark appearance.
    pub fn sync_system_appearance(appearance: WindowAppearance, cx: &mut App) {
        let Some(current) = cx.try_global::<Self>().copied() else {
            return;
        };
        if current.mode != ThemeMode::System {
            return;
        }
        let system_dark = ResolvedMode::from_window_appearance(appearance).is_dark();
        if current.resolved_mode.is_dark() != system_dark {
            Self::set(current.palette_id, current.mode, system_dark, cx);
        }
    }

    /// Returns the active [`NeonPalette`] (or Graphite Light if uninitialized).
    pub fn current_palette(cx: &App) -> NeonPalette {
        cx.try_global::<Self>()
            .map(|t| t.palette)
            .unwrap_or_else(|| NeonPalette::resolve(NeonPaletteId::Graphite, ResolvedMode::Light))
    }
}

/// Returns OpenType `FontFeatures` enabling tabular lining numerals (`tnum=1`).
pub fn tabular_nums_features() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".to_string(), 1)]))
}

/// Fluent typography helpers matching `docs/typography.md`.
pub trait NeonTypographyExt: Styled + Sized {
    /// Large bold tabular numerals for the Play scoreboard.
    fn text_scoreboard(self) -> Self {
        self.text_size(px(FONT_SIZE_SCOREBOARD))
            .font_weight(FontWeight::BOLD)
            .line_height(px(FONT_SIZE_SCOREBOARD))
            .tabular_nums()
    }

    fn text_page(self) -> Self {
        self.text_size(px(FONT_SIZE_PAGE))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(FONT_SIZE_PAGE * 1.2))
    }

    fn text_dialog(self) -> Self {
        self.text_size(px(FONT_SIZE_DIALOG))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(FONT_SIZE_DIALOG * 1.25))
    }

    fn text_question(self) -> Self {
        self.text_size(px(FONT_SIZE_QUESTION))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(FONT_SIZE_QUESTION * 1.3))
    }

    fn text_subject(self) -> Self {
        self.text_size(px(FONT_SIZE_SUBJECT))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(FONT_SIZE_SUBJECT * 1.35))
    }

    fn text_panel(self) -> Self {
        self.text_size(px(FONT_SIZE_PANEL))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(FONT_SIZE_PANEL * 1.4))
    }

    fn text_body(self) -> Self {
        self.text_size(px(FONT_SIZE_BODY))
            .font_weight(FontWeight::NORMAL)
            .line_height(px(FONT_SIZE_BODY * 1.5))
    }

    fn text_control(self) -> Self {
        self.text_size(px(FONT_SIZE_CONTROL))
            .font_weight(FontWeight::NORMAL)
            .line_height(px(FONT_SIZE_CONTROL * 1.5))
    }

    fn text_label(self) -> Self {
        self.text_size(px(FONT_SIZE_LABEL))
            .font_weight(FontWeight::MEDIUM)
            .line_height(px(FONT_SIZE_LABEL * 1.4))
    }

    fn text_table(self) -> Self {
        self.text_size(px(FONT_SIZE_TABLE))
            .font_weight(FontWeight::NORMAL)
            .line_height(px(20.0))
            .tabular_nums()
    }

    fn text_table_heading(self) -> Self {
        self.text_size(px(FONT_SIZE_TABLE_HEADING))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(16.0))
    }

    fn text_meta(self) -> Self {
        self.text_size(px(FONT_SIZE_META))
            .font_weight(FontWeight::NORMAL)
            .line_height(px(FONT_SIZE_META * 1.45))
    }

    fn text_micro(self) -> Self {
        self.text_size(px(FONT_SIZE_MICRO))
            .font_weight(FontWeight::NORMAL)
            .line_height(px(FONT_SIZE_MICRO * 1.4))
    }

    fn mono_font(self) -> Self {
        self.font_family(FONT_MONO_FAMILY)
    }

    fn tabular_nums(self) -> Self {
        self.font_features(tabular_nums_features())
    }
}

impl<T: Styled + Sized> NeonTypographyExt for T {}

/// Returns the logical pixel typography size for a named CSS role.
pub const fn role_font_size(role: &str) -> Pixels {
    match role.as_bytes() {
        b"scoreboard" => px(FONT_SIZE_SCOREBOARD),
        b"page" => px(FONT_SIZE_PAGE),
        b"dialog" => px(FONT_SIZE_DIALOG),
        b"question" => px(FONT_SIZE_QUESTION),
        b"subject" => px(FONT_SIZE_SUBJECT),
        b"panel" => px(FONT_SIZE_PANEL),
        b"body" | b"control" => px(FONT_SIZE_BODY),
        b"label" | b"table" => px(FONT_SIZE_TABLE),
        b"table-heading" | b"meta" => px(FONT_SIZE_META),
        _ => px(FONT_SIZE_MICRO),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_match_exact_hex_tokens() {
        let expected = [
            (
                NeonPaletteId::Graphite,
                ResolvedMode::Light,
                0xedeff2,
                0xffffff,
                0x2e58c4,
            ),
            (
                NeonPaletteId::Graphite,
                ResolvedMode::Dark,
                0x15171b,
                0x1f232a,
                0x90b2ff,
            ),
            (
                NeonPaletteId::Club,
                ResolvedMode::Light,
                0xeaf0eb,
                0xfbfdf9,
                0x2d644a,
            ),
            (
                NeonPaletteId::Club,
                ResolvedMode::Dark,
                0x131c18,
                0x1c2922,
                0x92d2ad,
            ),
            (
                NeonPaletteId::Paper,
                ResolvedMode::Light,
                0xeee8df,
                0xfffcf6,
                0x754e8c,
            ),
            (
                NeonPaletteId::Paper,
                ResolvedMode::Dark,
                0x1c1816,
                0x28221f,
                0xd0a8e8,
            ),
            (
                NeonPaletteId::Ocean,
                ResolvedMode::Light,
                0xe6eff8,
                0xf8fbff,
                0x1b5da6,
            ),
            (
                NeonPaletteId::Ocean,
                ResolvedMode::Dark,
                0x0f1a2b,
                0x17273f,
                0x80c0ff,
            ),
            (
                NeonPaletteId::Leonie,
                ResolvedMode::Light,
                0xf5e8f0,
                0xfff8fc,
                0x8c2e6b,
            ),
            (
                NeonPaletteId::Leonie,
                ResolvedMode::Dark,
                0x1c121d,
                0x2b1b2c,
                0xf2a0ce,
            ),
        ];

        for (id, mode, bg, surface, accent) in expected {
            let p = NeonPalette::resolve(id, mode);
            assert_eq!(p.bg_hex, RgbHex(bg), "{id:?} {mode:?} bg");
            assert_eq!(p.surface_hex, RgbHex(surface), "{id:?} {mode:?} surface");
            assert_eq!(p.accent_hex, RgbHex(accent), "{id:?} {mode:?} accent");
            assert_ne!(
                p.severity_colors(SeverityLevel::Doubtful),
                p.severity_colors(SeverityLevel::Bad)
            );
            assert_ne!(
                p.severity_colors(SeverityLevel::Bad),
                p.severity_colors(SeverityLevel::Blunder)
            );
        }
    }

    /// Verifies WCAG 2.1 SC 1.4.11 non-text contrast requirements,
    /// including `selected` rows/bars, focus rings, and semantic `Alert` wash contrast.
    #[test]
    fn control_border_meets_wcag_3_to_1_across_all_palettes() {
        for &id in NeonPaletteId::ALL {
            for &mode in ResolvedMode::ALL {
                let p = NeonPalette::resolve(id, mode);
                for (name, target) in [
                    ("surface", p.surface_hex),
                    ("surface_alt", p.surface_alt_hex),
                    ("bg", p.bg_hex),
                    ("selected", p.selected_hex),
                ] {
                    let ratio = p.control_border_hex.contrast_ratio(target);
                    assert!(
                        ratio >= 3.0,
                        "{id:?} {mode:?} control_border vs {name} contrast {ratio:.2} < 3.0"
                    );
                }

                // Focus ring (accent) must achieve >= 3.0:1 on surface and bg.
                for (name, target) in [("surface", p.surface_hex), ("bg", p.bg_hex)] {
                    let ratio = p.accent_hex.contrast_ratio(target);
                    assert!(
                        ratio >= 3.0,
                        "{id:?} {mode:?} focus ring vs {name} contrast {ratio:.2} < 3.0"
                    );
                }

                // Danger solid button must achieve >= 3.0:1 against bg & surface (SC 1.4.11),
                // >= 4.5:1 for white button text (SC 1.4.3), and have a distinct hover state.
                for (name, target) in [("surface", p.surface_hex), ("bg", p.bg_hex)] {
                    let ratio = p.danger_button_hex.contrast_ratio(target);
                    assert!(
                        ratio >= 3.0,
                        "{id:?} {mode:?} danger_button vs {name} contrast {ratio:.2} < 3.0"
                    );
                }
                let danger_text_ratio =
                    p.danger_button_text_hex.contrast_ratio(p.danger_button_hex);
                assert!(
                    danger_text_ratio >= 4.5,
                    "{id:?} {mode:?} danger_button white text contrast {danger_text_ratio:.2} < 4.5"
                );
                assert_ne!(
                    p.danger_button_hover_hex, p.danger_button_hex,
                    "{id:?} {mode:?} danger_button_hover must be distinct from danger_button"
                );

                // Primary shortcut keycap badge must achieve >= 4.5:1 (SC 1.4.3).
                let (keycap_bg_hex, keycap_fg_hex) = match mode {
                    ResolvedMode::Light => (
                        RgbHex(0x000000).mix_srgb(0.18, p.accent_hex),
                        p.accent_text_hex,
                    ),
                    ResolvedMode::Dark => (
                        RgbHex(0xffffff).mix_srgb(0.16, p.accent_hex),
                        p.accent_text_hex,
                    ),
                };
                let keycap_ratio = keycap_fg_hex.contrast_ratio(keycap_bg_hex);
                assert!(
                    keycap_ratio >= 4.5,
                    "{id:?} {mode:?} primary keycap contrast {keycap_ratio:.2} < 4.5"
                );

                // Primary hover state must be visibly distinct (>= 1.15:1) while preserving >= 4.5:1 text contrast.
                let hover_shift = p.accent_hover_hex.contrast_ratio(p.accent_hex);
                assert!(
                    hover_shift >= 1.15,
                    "{id:?} {mode:?} accent_hover shift {hover_shift:.2} < 1.15"
                );
                let hover_text_ratio = p.accent_text_hex.contrast_ratio(p.accent_hover_hex);
                assert!(
                    hover_text_ratio >= 4.5,
                    "{id:?} {mode:?} accent_text on accent_hover contrast {hover_text_ratio:.2} < 4.5"
                );

                // Card surface elevation vs canvas background must remain clearly legible.
                let surf_bg_ratio = p.surface_hex.contrast_ratio(p.bg_hex);
                assert!(
                    surf_bg_ratio >= 1.11,
                    "{id:?} {mode:?} surface vs bg contrast {surf_bg_ratio:.2} < 1.11"
                );
            }
        }
    }

    fn hsla_to_rgb_hex(color: Hsla) -> RgbHex {
        let rgba: gpui_kit::Rgba = color.into();
        let r = (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u32;
        let g = (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u32;
        let b = (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u32;
        RgbHex((r << 16) | (g << 8) | b)
    }

    #[gpui_kit::test]
    async fn gpui_theme_projection_maps_all_semantic_tokens_with_wcag_alert_contrast(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::component::theme::ThemeColor;

        cx.update(|cx| {
            gpui_kit::init(cx);
        });

        let sentinel = Hsla {
            h: 0.371,
            s: 0.913,
            l: 0.417,
            a: 0.91,
        };

        for &id in NeonPaletteId::ALL {
            for &mode in ResolvedMode::ALL {
                cx.update(|cx| {
                    // Seed every ThemeColor field with a sentinel before projecting,
                    // then verify zero sentinel leaks remain across all tokens.
                    Theme::update(cx, |theme| {
                        let c = &mut theme.colors;
                        *c = ThemeColor::default();
                        for field in [
                            &mut c.accent,
                            &mut c.accent_foreground,
                            &mut c.accordion,
                            &mut c.background,
                            &mut c.border,
                            &mut c.button,
                            &mut c.button_active,
                            &mut c.button_foreground,
                            &mut c.button_hover,
                            &mut c.button_danger,
                            &mut c.button_danger_active,
                            &mut c.button_danger_foreground,
                            &mut c.button_danger_hover,
                            &mut c.button_info,
                            &mut c.button_info_active,
                            &mut c.button_info_foreground,
                            &mut c.button_info_hover,
                            &mut c.button_primary,
                            &mut c.button_primary_active,
                            &mut c.button_primary_foreground,
                            &mut c.button_primary_hover,
                            &mut c.button_secondary,
                            &mut c.button_secondary_active,
                            &mut c.button_secondary_foreground,
                            &mut c.button_secondary_hover,
                            &mut c.button_success,
                            &mut c.button_success_active,
                            &mut c.button_success_foreground,
                            &mut c.button_success_hover,
                            &mut c.button_warning,
                            &mut c.button_warning_active,
                            &mut c.button_warning_foreground,
                            &mut c.button_warning_hover,
                            &mut c.group_box,
                            &mut c.group_box_foreground,
                            &mut c.caret,
                            &mut c.chart_1,
                            &mut c.chart_2,
                            &mut c.chart_3,
                            &mut c.chart_4,
                            &mut c.chart_5,
                            &mut c.chart_bullish,
                            &mut c.chart_bearish,
                            &mut c.chart_grid,
                            &mut c.danger,
                            &mut c.danger_active,
                            &mut c.danger_foreground,
                            &mut c.danger_hover,
                            &mut c.description_list_label,
                            &mut c.description_list_label_foreground,
                            &mut c.drag_border,
                            &mut c.drop_target,
                            &mut c.foreground,
                            &mut c.info,
                            &mut c.info_active,
                            &mut c.info_foreground,
                            &mut c.info_hover,
                            &mut c.input,
                            &mut c.link,
                            &mut c.link_active,
                            &mut c.link_hover,
                            &mut c.list,
                            &mut c.list_active,
                            &mut c.list_active_border,
                            &mut c.list_even,
                            &mut c.list_head,
                            &mut c.list_hover,
                            &mut c.list_highlight_foreground,
                            &mut c.muted,
                            &mut c.muted_foreground,
                            &mut c.popover,
                            &mut c.popover_foreground,
                            &mut c.primary,
                            &mut c.primary_active,
                            &mut c.primary_foreground,
                            &mut c.primary_hover,
                            &mut c.progress_bar,
                            &mut c.ring,
                            &mut c.scrollbar,
                            &mut c.scrollbar_thumb,
                            &mut c.scrollbar_thumb_hover,
                            &mut c.secondary,
                            &mut c.secondary_active,
                            &mut c.secondary_foreground,
                            &mut c.secondary_hover,
                            &mut c.selection,
                            &mut c.sidebar,
                            &mut c.sidebar_accent,
                            &mut c.sidebar_accent_foreground,
                            &mut c.sidebar_border,
                            &mut c.sidebar_foreground,
                            &mut c.sidebar_primary,
                            &mut c.sidebar_primary_foreground,
                            &mut c.skeleton,
                            &mut c.slider_bar,
                            &mut c.slider_thumb,
                            &mut c.success,
                            &mut c.success_foreground,
                            &mut c.success_hover,
                            &mut c.success_active,
                            &mut c.switch,
                            &mut c.switch_thumb,
                            &mut c.tab,
                            &mut c.tab_active,
                            &mut c.tab_active_foreground,
                            &mut c.tab_bar,
                            &mut c.tab_bar_segmented,
                            &mut c.tab_foreground,
                            &mut c.table,
                            &mut c.table_active,
                            &mut c.table_active_border,
                            &mut c.table_even,
                            &mut c.table_head,
                            &mut c.table_head_foreground,
                            &mut c.table_foot,
                            &mut c.table_foot_foreground,
                            &mut c.table_hover,
                            &mut c.table_row_border,
                            &mut c.title_bar,
                            &mut c.title_bar_border,
                            &mut c.status_bar,
                            &mut c.status_bar_border,
                            &mut c.warning,
                            &mut c.warning_active,
                            &mut c.warning_hover,
                            &mut c.warning_foreground,
                            &mut c.overlay,
                            &mut c.window_border,
                            &mut c.red,
                            &mut c.red_light,
                            &mut c.green,
                            &mut c.green_light,
                            &mut c.blue,
                            &mut c.blue_light,
                            &mut c.yellow,
                            &mut c.yellow_light,
                            &mut c.magenta,
                            &mut c.magenta_light,
                            &mut c.cyan,
                            &mut c.cyan_light,
                        ] {
                            *field = sentinel;
                        }
                    });

                    let p = NeonPalette::resolve(id, mode);
                    p.apply_to_gpui_theme(cx);
                    let c = Theme::global(cx).colors;

                    let all_tokens = [
                        ("accent", c.accent),
                        ("accent_foreground", c.accent_foreground),
                        ("accordion", c.accordion),
                        ("background", c.background),
                        ("border", c.border),
                        ("button", c.button),
                        ("button_active", c.button_active),
                        ("button_foreground", c.button_foreground),
                        ("button_hover", c.button_hover),
                        ("button_danger", c.button_danger),
                        ("button_danger_active", c.button_danger_active),
                        ("button_danger_foreground", c.button_danger_foreground),
                        ("button_danger_hover", c.button_danger_hover),
                        ("button_info", c.button_info),
                        ("button_info_active", c.button_info_active),
                        ("button_info_foreground", c.button_info_foreground),
                        ("button_info_hover", c.button_info_hover),
                        ("button_primary", c.button_primary),
                        ("button_primary_active", c.button_primary_active),
                        ("button_primary_foreground", c.button_primary_foreground),
                        ("button_primary_hover", c.button_primary_hover),
                        ("button_secondary", c.button_secondary),
                        ("button_secondary_active", c.button_secondary_active),
                        ("button_secondary_foreground", c.button_secondary_foreground),
                        ("button_secondary_hover", c.button_secondary_hover),
                        ("button_success", c.button_success),
                        ("button_success_active", c.button_success_active),
                        ("button_success_foreground", c.button_success_foreground),
                        ("button_success_hover", c.button_success_hover),
                        ("button_warning", c.button_warning),
                        ("button_warning_active", c.button_warning_active),
                        ("button_warning_foreground", c.button_warning_foreground),
                        ("button_warning_hover", c.button_warning_hover),
                        ("group_box", c.group_box),
                        ("group_box_foreground", c.group_box_foreground),
                        ("caret", c.caret),
                        ("chart_1", c.chart_1),
                        ("chart_2", c.chart_2),
                        ("chart_3", c.chart_3),
                        ("chart_4", c.chart_4),
                        ("chart_5", c.chart_5),
                        ("chart_bullish", c.chart_bullish),
                        ("chart_bearish", c.chart_bearish),
                        ("chart_grid", c.chart_grid),
                        ("danger", c.danger),
                        ("danger_active", c.danger_active),
                        ("danger_foreground", c.danger_foreground),
                        ("danger_hover", c.danger_hover),
                        ("description_list_label", c.description_list_label),
                        (
                            "description_list_label_foreground",
                            c.description_list_label_foreground,
                        ),
                        ("drag_border", c.drag_border),
                        ("drop_target", c.drop_target),
                        ("foreground", c.foreground),
                        ("info", c.info),
                        ("info_active", c.info_active),
                        ("info_foreground", c.info_foreground),
                        ("info_hover", c.info_hover),
                        ("input", c.input),
                        ("link", c.link),
                        ("link_active", c.link_active),
                        ("link_hover", c.link_hover),
                        ("list", c.list),
                        ("list_active", c.list_active),
                        ("list_active_border", c.list_active_border),
                        ("list_even", c.list_even),
                        ("list_head", c.list_head),
                        ("list_hover", c.list_hover),
                        ("list_highlight_foreground", c.list_highlight_foreground),
                        ("muted", c.muted),
                        ("muted_foreground", c.muted_foreground),
                        ("popover", c.popover),
                        ("popover_foreground", c.popover_foreground),
                        ("primary", c.primary),
                        ("primary_active", c.primary_active),
                        ("primary_foreground", c.primary_foreground),
                        ("primary_hover", c.primary_hover),
                        ("progress_bar", c.progress_bar),
                        ("ring", c.ring),
                        ("scrollbar", c.scrollbar),
                        ("scrollbar_thumb", c.scrollbar_thumb),
                        ("scrollbar_thumb_hover", c.scrollbar_thumb_hover),
                        ("secondary", c.secondary),
                        ("secondary_active", c.secondary_active),
                        ("secondary_foreground", c.secondary_foreground),
                        ("secondary_hover", c.secondary_hover),
                        ("selection", c.selection),
                        ("sidebar", c.sidebar),
                        ("sidebar_accent", c.sidebar_accent),
                        ("sidebar_accent_foreground", c.sidebar_accent_foreground),
                        ("sidebar_border", c.sidebar_border),
                        ("sidebar_foreground", c.sidebar_foreground),
                        ("sidebar_primary", c.sidebar_primary),
                        ("sidebar_primary_foreground", c.sidebar_primary_foreground),
                        ("skeleton", c.skeleton),
                        ("slider_bar", c.slider_bar),
                        ("slider_thumb", c.slider_thumb),
                        ("success", c.success),
                        ("success_foreground", c.success_foreground),
                        ("success_hover", c.success_hover),
                        ("success_active", c.success_active),
                        ("switch", c.switch),
                        ("switch_thumb", c.switch_thumb),
                        ("tab", c.tab),
                        ("tab_active", c.tab_active),
                        ("tab_active_foreground", c.tab_active_foreground),
                        ("tab_bar", c.tab_bar),
                        ("tab_bar_segmented", c.tab_bar_segmented),
                        ("tab_foreground", c.tab_foreground),
                        ("table", c.table),
                        ("table_active", c.table_active),
                        ("table_active_border", c.table_active_border),
                        ("table_even", c.table_even),
                        ("table_head", c.table_head),
                        ("table_head_foreground", c.table_head_foreground),
                        ("table_foot", c.table_foot),
                        ("table_foot_foreground", c.table_foot_foreground),
                        ("table_hover", c.table_hover),
                        ("table_row_border", c.table_row_border),
                        ("title_bar", c.title_bar),
                        ("title_bar_border", c.title_bar_border),
                        ("status_bar", c.status_bar),
                        ("status_bar_border", c.status_bar_border),
                        ("warning", c.warning),
                        ("warning_active", c.warning_active),
                        ("warning_hover", c.warning_hover),
                        ("warning_foreground", c.warning_foreground),
                        ("overlay", c.overlay),
                        ("window_border", c.window_border),
                        ("red", c.red),
                        ("red_light", c.red_light),
                        ("green", c.green),
                        ("green_light", c.green_light),
                        ("blue", c.blue),
                        ("blue_light", c.blue_light),
                        ("yellow", c.yellow),
                        ("yellow_light", c.yellow_light),
                        ("magenta", c.magenta),
                        ("magenta_light", c.magenta_light),
                        ("cyan", c.cyan),
                        ("cyan_light", c.cyan_light),
                    ];
                    for (name, token) in all_tokens {
                        assert_ne!(
                            token, sentinel,
                            "{id:?} {mode:?} left ThemeColor::{name} unmapped"
                        );
                    }

                    // Verify Alert text vs 4% tinted wash achieves >= 4.5:1 across all 4 semantic tones.
                    for (tone, fg) in [
                        ("info", c.info),
                        ("success", c.success),
                        ("warning", c.warning),
                        ("danger", c.danger),
                    ] {
                        let fg_hex = hsla_to_rgb_hex(fg);
                        for (surface_name, base_hex) in
                            [("surface", p.surface_hex), ("bg", p.bg_hex)]
                        {
                            let wash_hex = fg_hex.mix_srgb(0.04, base_hex);
                            let ratio = fg_hex.contrast_ratio(wash_hex);
                            assert!(
                                ratio >= 4.5,
                                "{id:?} {mode:?} Alert {tone} vs {surface_name} wash contrast {ratio:.2} < 4.5"
                            );
                        }
                    }
                });
            }
        }
    }

    #[test]
    fn system_mode_resolves_to_host_appearance() {
        assert_eq!(ThemeMode::System.resolve(false), ResolvedMode::Light);
        assert_eq!(ThemeMode::System.resolve(true), ResolvedMode::Dark);
        assert_eq!(ThemeMode::Light.resolve(true), ResolvedMode::Light);
        assert_eq!(ThemeMode::Dark.resolve(false), ResolvedMode::Dark);
    }

    #[test]
    fn equity_heatmap_meets_wcag_aa_contrast_across_all_palettes_and_intensities() {
        for &id in NeonPaletteId::ALL {
            for &mode in ResolvedMode::ALL {
                let p = NeonPalette::resolve(id, mode);

                assert_eq!(
                    p.equity_heatmap_hex(0.0),
                    (p.surface_alt_hex, p.text_hex),
                    "{id:?} {mode:?} neutral midpoint must match surface_alt/text"
                );
                assert_eq!(
                    p.equity_heatmap_hex(f32::NAN),
                    (p.surface_alt_hex, p.text_hex),
                    "{id:?} {mode:?} NaN must fall back to neutral"
                );
                assert_eq!(p.equity_heatmap_hex(-2.0), p.equity_heatmap_hex(-1.0));
                assert_eq!(p.equity_heatmap_hex(2.0), p.equity_heatmap_hex(1.0));

                let sample_bgs = [-1.0_f32, -0.5, 0.0, 0.5, 1.0].map(|t| p.equity_heatmap_hex(t).0);
                for pair in sample_bgs.windows(2) {
                    assert_ne!(
                        pair[0], pair[1],
                        "{id:?} {mode:?} adjacent heatmap anchors must remain visually distinct"
                    );
                }

                for step in -100..=100 {
                    let t = step as f32 / 100.0;
                    let (bg, fg) = p.equity_heatmap_hex(t);
                    let ratio = fg.contrast_ratio(bg);
                    assert!(
                        ratio >= 4.5,
                        "{id:?} {mode:?} heatmap contrast at t={t:+.2} is {ratio:.2} < 4.5"
                    );
                }
            }
        }
    }
}
