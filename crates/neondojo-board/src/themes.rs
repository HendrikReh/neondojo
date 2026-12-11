//! Built-in board themes (11 full 3D WebP boards across our Material Families,
//! 6 checker variants per side, 6 cube faces, and 6×2 dice faces), direct Rust
//! BGBlitz ZIP theme loader with full `prepare_themes.py`
//! security parity, Rec.709 luminance light/dark assignment, and GPUI
//! `RenderImage` texture cache (`RGBA → BGRA` swap, `~340×235` gallery
//! thumbnails, and LRU eviction via `cx.drop_image`).

use crate::geometry::{BgBlitzMetrics, BoardGeometry, NumberOrientation};
use anyhow::{Context, Result, anyhow, bail, ensure};
use gpui_kit::{App, Hsla, RenderImage, Window, rgb};
use image::{Frame, RgbaImage, imageops};
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::{HashMap, HashSet, VecDeque, hash_map::Entry};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use zip::ZipArchive;

/// Special `dice_theme` value meaning "follow the active board theme"
/// (`shared/configuration-options.json::default_dice_theme`).
pub const MATCH_BOARD_DICE: &str = "match-board";

// Security limits mirrored 1:1 from `tools/prepare_themes.py`.
pub const MAX_ARCHIVE_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_EXPANDED_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_ARCHIVE_ENTRIES: usize = 2_000;
pub const MAX_XML_BYTES: usize = 1024 * 1024;
pub const MAX_IMAGE_DIM: u32 = 8_192;
pub const MAX_COORD: i32 = 8_192;
pub const MAX_CHECKER_PIXELS: u64 = 1_024 * 1_024;
pub const MAX_CHECKER_VARIANTS: usize = 32;

/// Gallery thumbnail target width in physical pixels (`~320×216` for 1.48 ratio).
pub const GALLERY_THUMB_MAX_WIDTH: u32 = 320;
/// Downscaled full-board thumbnail dimensions for built-in gallery previews
/// (matches `NATIVE_WIDTH × NATIVE_HEIGHT` 680×470 ratio at crisp Retina resolution).
const BUILTIN_GALLERY_BOARD_W: u32 = 340;
const BUILTIN_GALLERY_BOARD_H: u32 = 235;

/// Cached GPU textures for rendering a full built-in board preview in
/// `BoardGalleryTile` without disturbing `ThemeAtlasCache` LRU slots.
#[derive(Clone)]
pub struct BuiltInGalleryAssets {
    pub board: Option<Arc<RenderImage>>,
    pub white_checker: Option<Arc<RenderImage>>,
    pub black_checker: Option<Arc<RenderImage>>,
    pub cube: Option<Arc<RenderImage>>,
    pub white_dice_3: Option<Arc<RenderImage>>,
    pub white_dice_2: Option<Arc<RenderImage>>,
}

static BUILTIN_GALLERY_CACHE: LazyLock<Mutex<HashMap<BuiltInThemeId, BuiltInGalleryAssets>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static BUILTIN_GALLERY_IN_FLIGHT: LazyLock<Mutex<HashSet<BuiltInThemeId>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// Non-blocking cache lookup for built-in gallery preview textures.
///
/// Returns `None` if this theme has not been decoded yet so `paint()` never
/// blocks the UI thread on `resvg` or WebP decoding.
pub fn try_builtin_gallery_assets(theme: BuiltInThemeId) -> Option<BuiltInGalleryAssets> {
    BUILTIN_GALLERY_CACHE
        .lock()
        .expect("builtin gallery cache lock")
        .get(&theme)
        .cloned()
}

/// Claims an off-thread decode job for `theme`'s gallery preview textures.
///
/// Returns `true` only once per uncached theme while decode is in flight.
pub fn claim_builtin_gallery_decode(theme: BuiltInThemeId) -> bool {
    if try_builtin_gallery_assets(theme).is_some() {
        return false;
    }
    BUILTIN_GALLERY_IN_FLIGHT
        .lock()
        .expect("builtin gallery in-flight lock")
        .insert(theme)
}

/// Decodes embedded WebP sprites and downscales the 3D board texture for a
/// built-in gallery tile, caching the result and clearing its in-flight reservation.
pub fn decode_builtin_gallery_assets(theme: BuiltInThemeId) -> BuiltInGalleryAssets {
    let board = image::load_from_memory(theme.board_webp()).ok().map(|img| {
        let resized = imageops::resize(
            &img.to_rgba8(),
            BUILTIN_GALLERY_BOARD_W,
            BUILTIN_GALLERY_BOARD_H,
            imageops::FilterType::Triangle,
        );
        render_image_from_rgba(resized)
    });
    let white_checker = image::load_from_memory(theme.checker_webps(true)[0])
        .ok()
        .map(|img| render_image_from_rgba(img.to_rgba8()));
    let black_checker = image::load_from_memory(theme.checker_webps(false)[0])
        .ok()
        .map(|img| render_image_from_rgba(img.to_rgba8()));
    let cube = image::load_from_memory(theme.cube_webp())
        .ok()
        .map(|img| render_image_from_rgba(img.to_rgba8()));
    let white_dice_3 = image::load_from_memory(theme.dice_face_webps(true)[2])
        .ok()
        .map(|img| render_image_from_rgba(img.to_rgba8()));
    let white_dice_2 = image::load_from_memory(theme.dice_face_webps(true)[1])
        .ok()
        .map(|img| render_image_from_rgba(img.to_rgba8()));
    let assets = BuiltInGalleryAssets {
        board,
        white_checker,
        black_checker,
        cube,
        white_dice_3,
        white_dice_2,
    };
    {
        let mut cache = BUILTIN_GALLERY_CACHE
            .lock()
            .expect("builtin gallery cache lock");
        cache.insert(theme, assets.clone());
    }
    BUILTIN_GALLERY_IN_FLIGHT
        .lock()
        .expect("builtin gallery in-flight lock")
        .remove(&theme);
    assets
}

/// Returns cached gallery preview textures for a built-in board theme,
/// decoding embedded WebP sprites and rasterizing any SVG surface once.
pub fn builtin_gallery_assets(theme: BuiltInThemeId) -> BuiltInGalleryAssets {
    if let Some(cached) = try_builtin_gallery_assets(theme) {
        return cached;
    }
    decode_builtin_gallery_assets(theme)
}
/// Quantization bucket for rasterized `resvg` surface textures.
pub const SURFACE_RASTER_BUCKET_PX: u32 = 64;
/// Default max resident full-resolution BGBlitz themes in GPU atlas memory.
pub const DEFAULT_MAX_RESIDENT_BGBLITZ: usize = 3;

/// Embedded 3D WebP asset bundle for one built-in theme (generated by
/// `tools/generate_board_assets.py`).
struct BuiltInThemeAssets {
    board: &'static [u8],
    white_checkers: [&'static [u8]; 6],
    black_checkers: [&'static [u8]; 6],
    cube_faces: [&'static [u8]; 6],
    white_dice: [&'static [u8]; 6],
    black_dice: [&'static [u8]; 6],
}

macro_rules! builtin_theme_assets {
    ($slug:literal) => {
        BuiltInThemeAssets {
            board: include_bytes!(concat!("../assets/boards/", $slug, ".webp")),
            white_checkers: [
                include_bytes!(concat!("../assets/checkers/", $slug, "-white-0.webp")),
                include_bytes!(concat!("../assets/checkers/", $slug, "-white-1.webp")),
                include_bytes!(concat!("../assets/checkers/", $slug, "-white-2.webp")),
                include_bytes!(concat!("../assets/checkers/", $slug, "-white-3.webp")),
                include_bytes!(concat!("../assets/checkers/", $slug, "-white-4.webp")),
                include_bytes!(concat!("../assets/checkers/", $slug, "-white-5.webp")),
            ],
            black_checkers: [
                include_bytes!(concat!("../assets/checkers/", $slug, "-black-0.webp")),
                include_bytes!(concat!("../assets/checkers/", $slug, "-black-1.webp")),
                include_bytes!(concat!("../assets/checkers/", $slug, "-black-2.webp")),
                include_bytes!(concat!("../assets/checkers/", $slug, "-black-3.webp")),
                include_bytes!(concat!("../assets/checkers/", $slug, "-black-4.webp")),
                include_bytes!(concat!("../assets/checkers/", $slug, "-black-5.webp")),
            ],
            cube_faces: [
                include_bytes!(concat!("../assets/cubes/", $slug, "-2.webp")),
                include_bytes!(concat!("../assets/cubes/", $slug, "-4.webp")),
                include_bytes!(concat!("../assets/cubes/", $slug, "-8.webp")),
                include_bytes!(concat!("../assets/cubes/", $slug, "-16.webp")),
                include_bytes!(concat!("../assets/cubes/", $slug, "-32.webp")),
                include_bytes!(concat!("../assets/cubes/", $slug, "-64.webp")),
            ],
            white_dice: [
                include_bytes!(concat!("../assets/dice/", $slug, "-white-1.webp")),
                include_bytes!(concat!("../assets/dice/", $slug, "-white-2.webp")),
                include_bytes!(concat!("../assets/dice/", $slug, "-white-3.webp")),
                include_bytes!(concat!("../assets/dice/", $slug, "-white-4.webp")),
                include_bytes!(concat!("../assets/dice/", $slug, "-white-5.webp")),
                include_bytes!(concat!("../assets/dice/", $slug, "-white-6.webp")),
            ],
            black_dice: [
                include_bytes!(concat!("../assets/dice/", $slug, "-black-1.webp")),
                include_bytes!(concat!("../assets/dice/", $slug, "-black-2.webp")),
                include_bytes!(concat!("../assets/dice/", $slug, "-black-3.webp")),
                include_bytes!(concat!("../assets/dice/", $slug, "-black-4.webp")),
                include_bytes!(concat!("../assets/dice/", $slug, "-black-5.webp")),
                include_bytes!(concat!("../assets/dice/", $slug, "-black-6.webp")),
            ],
        }
    };
}

const ASSETS_FOREST: BuiltInThemeAssets = builtin_theme_assets!("forest");
const ASSETS_WALNUT: BuiltInThemeAssets = builtin_theme_assets!("walnut");
const ASSETS_SLATE: BuiltInThemeAssets = builtin_theme_assets!("slate");
const ASSETS_MOONSTONE: BuiltInThemeAssets = builtin_theme_assets!("moonstone");
const ASSETS_VIRIDIAN: BuiltInThemeAssets = builtin_theme_assets!("viridian");
const ASSETS_TERRA_ROSSA: BuiltInThemeAssets = builtin_theme_assets!("terra-rossa");
const ASSETS_ION: BuiltInThemeAssets = builtin_theme_assets!("ion");
const ASSETS_PELAGIC: BuiltInThemeAssets = builtin_theme_assets!("pelagic");
const ASSETS_CARBON: BuiltInThemeAssets = builtin_theme_assets!("carbon");
const ASSETS_LEONIE: BuiltInThemeAssets = builtin_theme_assets!("leonie");
const ASSETS_MIAMI: BuiltInThemeAssets = builtin_theme_assets!("miami");

/// Canonical identifiers for the built-in board themes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuiltInThemeId {
    Forest,
    Walnut,
    Slate,
    Moonstone,
    Viridian,
    TerraRossa,
    Ion,
    Pelagic,
    Carbon,
    Leonie,
    Miami,
}

impl BuiltInThemeId {
    pub const ALL: [Self; 11] = [
        Self::Forest,
        Self::Walnut,
        Self::Slate,
        Self::Moonstone,
        Self::Viridian,
        Self::TerraRossa,
        Self::Ion,
        Self::Pelagic,
        Self::Carbon,
        Self::Leonie,
        Self::Miami,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Forest => "forest",
            Self::Walnut => "walnut",
            Self::Slate => "slate",
            Self::Moonstone => "moonstone",
            Self::Viridian => "viridian",
            Self::TerraRossa => "terra-rossa",
            Self::Ion => "ion",
            Self::Pelagic => "pelagic",
            Self::Carbon => "carbon",
            Self::Leonie => "leonie",
            Self::Miami => "miami",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Forest => "Forest",
            Self::Walnut => "Walnut",
            Self::Slate => "Slate",
            Self::Moonstone => "Moonstone",
            Self::Viridian => "Viridian",
            Self::TerraRossa => "Terra Rossa",
            Self::Ion => "Ion",
            Self::Pelagic => "Pelagic",
            Self::Carbon => "Carbon",
            Self::Leonie => "Leonie",
            Self::Miami => "Miami",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "forest" => Some(Self::Forest),
            "walnut" => Some(Self::Walnut),
            "slate" => Some(Self::Slate),
            "moonstone" => Some(Self::Moonstone),
            "viridian" => Some(Self::Viridian),
            "terra-rossa" => Some(Self::TerraRossa),
            "ion" => Some(Self::Ion),
            "pelagic" => Some(Self::Pelagic),
            "carbon" => Some(Self::Carbon),
            "leonie" => Some(Self::Leonie),
            "miami" => Some(Self::Miami),
            _ => None,
        }
    }

    const fn assets(self) -> &'static BuiltInThemeAssets {
        match self {
            Self::Forest => &ASSETS_FOREST,
            Self::Walnut => &ASSETS_WALNUT,
            Self::Slate => &ASSETS_SLATE,
            Self::Moonstone => &ASSETS_MOONSTONE,
            Self::Viridian => &ASSETS_VIRIDIAN,
            Self::TerraRossa => &ASSETS_TERRA_ROSSA,
            Self::Ion => &ASSETS_ION,
            Self::Pelagic => &ASSETS_PELAGIC,
            Self::Carbon => &ASSETS_CARBON,
            Self::Leonie => &ASSETS_LEONIE,
            Self::Miami => &ASSETS_MIAMI,
        }
    }

    /// Full 1360×940 3D WebP board cabinet, trays, felt, and inlaid points.
    pub const fn board_webp(self) -> &'static [u8] {
        self.assets().board
    }

    /// Legacy SVG surface hook (all built-in themes now use full 3D WebP boards).
    pub const fn surface_svg(self) -> Option<&'static [u8]> {
        None
    }

    /// 6 unique 192×192 3D WebP checker variants with baked cast shadows.
    pub const fn checker_webps(self, white: bool) -> [&'static [u8]; 6] {
        if white {
            self.assets().white_checkers
        } else {
            self.assets().black_checkers
        }
    }

    /// 6 pre-rendered 160×160 3D WebP cube faces ordered `[2, 4, 8, 16, 32, 64]`.
    pub const fn cube_face_webps(self) -> [&'static [u8]; 6] {
        self.assets().cube_faces
    }

    /// Maps a backgammon doubling cube value (`1, 2, 4, 8, 16, 32, 64`) to its
    /// index in `cube_face_webps()` (`1` displays the centered `64` face).
    pub const fn cube_face_index(cube_value: i32) -> usize {
        match cube_value {
            2 => 0,
            4 => 1,
            8 => 2,
            16 => 3,
            32 => 4,
            _ => 5,
        }
    }

    /// Default `64` doubling cube face WebP (used for gallery tiles and fallback).
    pub const fn cube_webp(self) -> &'static [u8] {
        self.assets().cube_faces[5]
    }

    /// 6 pre-rendered 128×128 3D WebP die faces (`1..=6`) for `white` or dark dice.
    pub const fn dice_face_webps(self, white: bool) -> [&'static [u8]; 6] {
        if white {
            self.assets().white_dice
        } else {
            self.assets().black_dice
        }
    }

    /// Exact color specification for this built-in board surface, typography, and fallback pieces.
    pub const fn palette(self) -> BuiltInBoardPalette {
        match self {
            Self::Forest => BuiltInBoardPalette {
                frame: 0x452b1c,
                felt: 0x255644,
                bar: 0x452b1c,
                point_light: 0xdfd0ad,
                point_dark: 0x8a482d,
                white_checker: 0xf6ecda,
                black_checker: 0x3f2416,
                inlay: Some(0xc8a468),
                point_number: 0xe6d8bc,
                cube_numeral: 0xf0d592,
                die_light: 0xf4ead3,
                die_dark: 0x5a2b19,
            },
            Self::Walnut => BuiltInBoardPalette {
                frame: 0x3d2417,
                felt: 0xd5be96,
                bar: 0x3d2417,
                point_light: 0xba8956,
                point_dark: 0x6f3923,
                white_checker: 0xfaf0dc,
                black_checker: 0x3c2216,
                inlay: Some(0xd4b074),
                point_number: 0xebd9bc,
                cube_numeral: 0xf5dfa8,
                die_light: 0xfaf0d7,
                die_dark: 0x572d1c,
            },
            Self::Slate => BuiltInBoardPalette {
                frame: 0x28343e,
                felt: 0x9aaeb9,
                bar: 0x28343e,
                point_light: 0xd6e1e7,
                point_dark: 0x476474,
                white_checker: 0xf5f8fa,
                black_checker: 0x243644,
                inlay: Some(0xaab8c2),
                point_number: 0xe1eaf0,
                cube_numeral: 0xf2f6f9,
                die_light: 0xedf6f9,
                die_dark: 0x283c4c,
            },
            Self::Moonstone => BuiltInBoardPalette {
                frame: 0x242d38,
                felt: 0x8ea1b0,
                bar: 0x242d38,
                point_light: 0xcfdbe4,
                point_dark: 0x4d6278,
                white_checker: 0xf3f7fb,
                black_checker: 0x213147,
                inlay: Some(0xcfd7e0),
                point_number: 0xe1eaf3,
                cube_numeral: 0x1d2836,
                die_light: 0xf4f7fc,
                die_dark: 0x304a8a,
            },
            Self::Viridian => BuiltInBoardPalette {
                frame: 0x1b2421,
                felt: 0x2b6e5d,
                bar: 0x1b2421,
                point_light: 0xbfd4b2,
                point_dark: 0x12332c,
                white_checker: 0xf5ecd8,
                black_checker: 0x154035,
                inlay: Some(0xd8ba75),
                point_number: 0xe0d9c4,
                cube_numeral: 0x1c2822,
                die_light: 0xf2eedf,
                die_dark: 0x182c24,
            },
            Self::TerraRossa => BuiltInBoardPalette {
                frame: 0x38201a,
                felt: 0xd4aa7b,
                bar: 0x38201a,
                point_light: 0xe3cba2,
                point_dark: 0x9c4832,
                white_checker: 0xfaf2e4,
                black_checker: 0x5c2418,
                inlay: Some(0xd9a86c),
                point_number: 0xeee0c9,
                cube_numeral: 0x2b1710,
                die_light: 0xfbf0d8,
                die_dark: 0xa82124,
            },
            Self::Ion => BuiltInBoardPalette {
                frame: 0x192038,
                felt: 0x222748,
                bar: 0x192038,
                point_light: 0x5ca7bc,
                point_dark: 0x4b3f7d,
                white_checker: 0xf3dfeb,
                black_checker: 0x264472,
                inlay: Some(0x5d8fa8),
                point_number: 0xdce6f7,
                cube_numeral: 0xf3f5ff,
                die_light: 0xf3e8fa,
                die_dark: 0x4e3f96,
            },
            Self::Pelagic => BuiltInBoardPalette {
                frame: 0x19253b,
                felt: 0x3475ad,
                bar: 0x19253b,
                point_light: 0x9bc4e4,
                point_dark: 0x26548a,
                white_checker: 0xf2f5f9,
                black_checker: 0x132f7a,
                inlay: Some(0x5e7da6),
                point_number: 0xd5e2f2,
                cube_numeral: 0x162842,
                die_light: 0xf0f4f8,
                die_dark: 0x163980,
            },
            Self::Carbon => BuiltInBoardPalette {
                frame: 0x26292f,
                felt: 0x32373d,
                bar: 0x26292f,
                point_light: 0xaeb5ba,
                point_dark: 0xc06d50,
                white_checker: 0xede2d4,
                black_checker: 0x1e2228,
                inlay: Some(0x59606c),
                point_number: 0xd0d7de,
                cube_numeral: 0xf4f6f8,
                die_light: 0xece8e1,
                die_dark: 0xb54b32,
            },
            Self::Leonie => BuiltInBoardPalette {
                frame: 0x54253d,
                felt: 0xf0b8d2,
                bar: 0x54253d,
                point_light: 0xebc3d5,
                point_dark: 0xa84b7d,
                white_checker: 0xfff3f9,
                black_checker: 0x5c274c,
                inlay: Some(0xe0a2b8),
                point_number: 0xfff0f7,
                cube_numeral: 0x4e213e,
                die_light: 0xffedf5,
                die_dark: 0x632e54,
            },
            Self::Miami => BuiltInBoardPalette {
                frame: 0x52c2d8,
                felt: 0xf29ca0,
                bar: 0x52c2d8,
                point_light: 0xf2db86,
                point_dark: 0xbde0db,
                white_checker: 0xf0eee7,
                black_checker: 0x1e4ad8,
                inlay: None,
                point_number: 0x0b3140,
                cube_numeral: 0x1d130d,
                die_light: 0xf4f6fa,
                die_dark: 0x1d4ad6,
            },
        }
    }
}

/// RGB hex palette for a built-in board theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltInBoardPalette {
    pub frame: u32,
    pub felt: u32,
    pub bar: u32,
    pub point_light: u32,
    pub point_dark: u32,
    pub white_checker: u32,
    pub black_checker: u32,
    pub inlay: Option<u32>,
    pub point_number: u32,
    pub cube_numeral: u32,
    pub die_light: u32,
    pub die_dark: u32,
}

impl BuiltInBoardPalette {
    pub fn rail_highlight(self) -> Hsla {
        match self.inlay {
            Some(inlay) => srgb_mix(self.frame, inlay, 0.23),
            None => rgb(self.frame).into(),
        }
    }

    pub fn rail_shadow(self) -> Hsla {
        match self.inlay {
            Some(_) => srgb_mix(self.frame, 0x000000, 0.32),
            None => rgb(self.frame).into(),
        }
    }

    pub fn die_edge_stops(self, light: bool) -> (Hsla, Hsla) {
        let base = if light { self.die_light } else { self.die_dark };
        (
            srgb_mix(base, 0xffffff, 0.52),
            srgb_mix(base, 0x000000, 0.44),
        )
    }

    pub fn die_face_stops(self, light: bool) -> (Hsla, Hsla) {
        let base = if light { self.die_light } else { self.die_dark };
        if light {
            (
                srgb_mix(base, 0xffffff, 0.16),
                srgb_mix(base, 0x000000, 0.12),
            )
        } else {
            (
                srgb_mix(base, 0x000000, 0.16),
                srgb_mix(base, 0xffffff, 0.12),
            )
        }
    }
}

/// Linear sRGB `color-mix(in srgb, base, other ratio)`.
pub fn srgb_mix(base: u32, other: u32, ratio: f32) -> Hsla {
    let r = ratio.clamp(0.0, 1.0);
    let mix_ch = |a: u32, b: u32| -> u32 {
        (((a as f32) * (1.0 - r) + (b as f32) * r).round() as u32).min(255)
    };
    let red = mix_ch((base >> 16) & 0xff, (other >> 16) & 0xff);
    let green = mix_ch((base >> 8) & 0xff, (other >> 8) & 0xff);
    let blue = mix_ch(base & 0xff, other & 0xff);
    rgb((red << 16) | (green << 8) | blue).into()
}

/// Preset colors for interactive move-preview arrows (Play and checker practice).
///
/// Order and identifiers mirror `shared/configuration-options.json::move_preview_arrow_colors`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MovePreviewArrowColor {
    #[default]
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Purple,
    Red,
    White,
}

impl MovePreviewArrowColor {
    pub const ALL: [Self; 8] = [
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Cyan,
        Self::Blue,
        Self::Purple,
        Self::Red,
        Self::White,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Green => "green",
            Self::Cyan => "cyan",
            Self::Blue => "blue",
            Self::Purple => "purple",
            Self::Red => "red",
            Self::White => "white",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "orange" => Some(Self::Orange),
            "yellow" => Some(Self::Yellow),
            "green" => Some(Self::Green),
            "cyan" => Some(Self::Cyan),
            "blue" => Some(Self::Blue),
            "purple" => Some(Self::Purple),
            "red" => Some(Self::Red),
            "white" => Some(Self::White),
            _ => None,
        }
    }

    /// Core arrow fill color (24-bit sRGB).
    pub const fn fill_rgb(self) -> u32 {
        match self {
            Self::Orange => 0xf97316,
            Self::Yellow => 0xfacc15,
            Self::Green => 0x28be68,
            Self::Cyan => 0x06b6d4,
            Self::Blue => 0x3b82f6,
            Self::Purple => 0xa855f7,
            Self::Red => 0xef4444,
            Self::White => 0xf8fafc,
        }
    }

    /// Inner contrast halo matching the analysis arrow style (`0xfffde8` for vivid colors,
    /// muted slate for White so it stays legible against light boards).
    pub const fn halo_rgb(self) -> u32 {
        match self {
            Self::White => 0x475569,
            _ => 0xfffde8,
        }
    }

    /// Outer dark outline tinted to match each arrow color, aligned with the analysis green outline (`0x10291c`).
    pub const fn outline_rgb(self) -> u32 {
        match self {
            Self::Orange => 0x2b1404,
            Self::Yellow => 0x292004,
            Self::Green => 0x10291c,
            Self::Cyan => 0x08262e,
            Self::Blue => 0x0d1b36,
            Self::Purple => 0x220d36,
            Self::Red => 0x2e0b0b,
            Self::White => 0x0f172a,
        }
    }
}

/// Independent surface / checker / cube / dice theme configuration matching
/// `shared/configuration-options.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardThemeConfig {
    pub board_theme: String,
    pub checker_theme: Option<String>,
    pub cube_theme: Option<String>,
    pub dice_theme: Option<String>,
    /// Preset color ID for interactive hover move-preview arrows (`"orange"` by default).
    pub move_preview_arrow_color: String,
    /// Opacity percentage (`20..=100`, default `100`) for interactive hover move-preview arrows.
    pub move_preview_arrow_opacity: i32,
}

impl Default for BoardThemeConfig {
    fn default() -> Self {
        Self {
            board_theme: BuiltInThemeId::Forest.as_str().to_string(),
            checker_theme: None,
            cube_theme: None,
            dice_theme: Some(MATCH_BOARD_DICE.to_string()),
            move_preview_arrow_color: MovePreviewArrowColor::Orange.as_str().to_string(),
            move_preview_arrow_opacity: 100,
        }
    }
}

impl BoardThemeConfig {
    pub fn resolved_checker_id(&self) -> &str {
        self.checker_theme
            .as_deref()
            .unwrap_or(self.board_theme.as_str())
    }

    pub fn resolved_cube_id(&self) -> &str {
        self.cube_theme
            .as_deref()
            .unwrap_or(self.board_theme.as_str())
    }

    pub fn resolved_dice_id(&self) -> &str {
        match self.dice_theme.as_deref() {
            Some(MATCH_BOARD_DICE) => self.board_theme.as_str(),
            Some(explicit) if !explicit.is_empty() => explicit,
            _ => self.resolved_checker_id(),
        }
    }

    pub fn resolved_move_preview_arrow_color(&self) -> MovePreviewArrowColor {
        MovePreviewArrowColor::parse(&self.move_preview_arrow_color).unwrap_or_default()
    }

    /// Returns clamped alpha in `0.20..=1.0` derived from `move_preview_arrow_opacity`.
    pub fn resolved_move_preview_arrow_opacity(&self) -> f32 {
        let (min, max, _) = neondojo_rules::options::move_preview_arrow_opacity_bounds();
        (self.move_preview_arrow_opacity.clamp(min, max) as f32) / 100.0
    }
}

/// Swaps RGBA byte order to GPUI Metal's required BGRA byte order in place.
pub fn rgba_to_bgra(pixels: &mut [u8]) {
    let (chunks, _) = pixels.as_chunks_mut::<4>();
    for px in chunks {
        px.swap(0, 2);
    }
}

/// Builds a GPUI `RenderImage` from straight RGBA pixels by performing the
/// required `RGBA → BGRA` channel swap.
pub fn render_image_from_rgba(mut img: RgbaImage) -> Arc<RenderImage> {
    rgba_to_bgra(img.as_mut());
    Arc::new(RenderImage::new([Frame::new(img)]))
}

/// Builds a GPUI `RenderImage` with every pixel's alpha multiplied by `factor`
/// (used for `0.28`-opacity used dice and half-used double dice).
pub fn render_image_with_alpha(source: &RgbaImage, factor: f32) -> Arc<RenderImage> {
    let mut img = source.clone();
    let f = factor.clamp(0.0, 1.0);
    for px in img.pixels_mut() {
        px.0[3] = (f32::from(px.0[3]) * f).round() as u8;
    }
    render_image_from_rgba(img)
}

/// Flips an RGBA image horizontally and/or vertically and uploads as a BGRA
/// `RenderImage`.
pub fn render_image_flipped(source: &RgbaImage, flip_x: bool, flip_y: bool) -> Arc<RenderImage> {
    let mut img = source.clone();
    if flip_x {
        imageops::flip_horizontal_in_place(&mut img);
    }
    if flip_y {
        imageops::flip_vertical_in_place(&mut img);
    }
    render_image_from_rgba(img)
}

/// Flips an existing BGRA `RenderImage` horizontally and/or vertically without
/// needing a duplicate CPU RGBA buffer pinned alongside the GPU image.
pub fn flip_render_image(
    source: &RenderImage,
    flip_x: bool,
    flip_y: bool,
) -> Option<Arc<RenderImage>> {
    let bytes = source.as_bytes(0)?;
    let dims = source.size(0);
    let w = u32::try_from(dims.width.0).ok()?;
    let h = u32::try_from(dims.height.0).ok()?;
    let mut img = RgbaImage::from_raw(w, h, bytes.to_vec())?;
    if flip_x {
        imageops::flip_horizontal_in_place(&mut img);
    }
    if flip_y {
        imageops::flip_vertical_in_place(&mut img);
    }
    Some(Arc::new(RenderImage::new([Frame::new(img)])))
}

/// Quantizes a pixel dimension up to the nearest `SURFACE_RASTER_BUCKET_PX`
/// bucket (`64..=4096`) to keep the `resvg` cache bounded during window resize.
pub fn quantize_surface_dim(pixels: u32) -> u32 {
    let b = SURFACE_RASTER_BUCKET_PX;
    pixels.max(b).div_ceil(b).saturating_mul(b).clamp(b, 4096)
}

static PARSED_SURFACE_TREES: LazyLock<HashMap<BuiltInThemeId, Arc<resvg::usvg::Tree>>> =
    LazyLock::new(|| {
        let mut map = HashMap::new();
        let opts = resvg::usvg::Options::default();
        for theme in BuiltInThemeId::ALL {
            if let Some(svg_bytes) = theme.surface_svg()
                && let Ok(tree) = resvg::usvg::Tree::from_data(svg_bytes, &opts)
            {
                map.insert(theme, Arc::new(tree));
            }
        }
        map
    });

/// Warms the pre-parsed `usvg::Tree` cache off the UI thread so first-frame
/// surface rasterization never parses SVGs on the main thread.
pub fn warm_builtin_surface_trees() {
    let _ = LazyLock::force(&PARSED_SURFACE_TREES);
}

/// Returns the pre-parsed `usvg::Tree` for a textured built-in surface theme.
pub fn parsed_builtin_surface_tree(theme: BuiltInThemeId) -> Option<Arc<resvg::usvg::Tree>> {
    PARSED_SURFACE_TREES.get(&theme).cloned()
}

/// Rasterizes an already-parsed `usvg::Tree` via `resvg` into a BGRA GPUI
/// `RenderImage` at `(width, height)` pixels.
pub fn rasterize_surface_tree(
    tree: &resvg::usvg::Tree,
    width: u32,
    height: u32,
) -> Result<Arc<RenderImage>> {
    let w = width.clamp(1, 4096);
    let h = height.clamp(1, 4096);
    let svg_size = tree.size();
    let sx = w as f32 / svg_size.width().max(1.0);
    let sy = h as f32 / svg_size.height().max(1.0);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| anyhow!("failed to allocate {w}x{h} pixmap for surface SVG"))?;
    resvg::render(
        tree,
        resvg::tiny_skia::Transform::from_scale(sx, sy),
        &mut pixmap.as_mut(),
    );

    // tiny_skia outputs premultiplied RGBA; convert to straight RGBA then BGRA.
    let mut rgba = pixmap.take();
    let (chunks, _) = rgba.as_chunks_mut::<4>();
    for px in chunks {
        let a = px[3];
        if a > 0 && a < 255 {
            let inv = 255.0 / f32::from(a);
            px[0] = (f32::from(px[0]) * inv).round() as u8;
            px[1] = (f32::from(px[1]) * inv).round() as u8;
            px[2] = (f32::from(px[2]) * inv).round() as u8;
        }
        px.swap(0, 2); // RGBA -> BGRA
    }
    let img = RgbaImage::from_raw(w, h, rgba)
        .ok_or_else(|| anyhow!("surface SVG buffer size mismatch"))?;
    Ok(Arc::new(RenderImage::new([Frame::new(img)])))
}

/// Rasterizes one of the 6 built-in full-color surface SVGs via `resvg` into a
/// BGRA GPUI `RenderImage` at `(width, height)` pixels.
pub fn rasterize_surface_svg(
    svg_bytes: &[u8],
    width: u32,
    height: u32,
) -> Result<Arc<RenderImage>> {
    let tree = resvg::usvg::Tree::from_data(svg_bytes, &resvg::usvg::Options::default())
        .context("parse built-in surface SVG")?;
    rasterize_surface_tree(&tree, width, height)
}

/// Mean Rec.709 relative luminance (`0.0..=255.0`) of opaque pixels (`alpha >=
/// 128`), matching `tools/prepare_themes.py::png_luminance`.
pub fn mean_opaque_luminance(img: &RgbaImage) -> Result<f64> {
    let (w, h) = img.dimensions();
    ensure!(
        u64::from(w) * u64::from(h) <= MAX_CHECKER_PIXELS,
        "Checker artwork has more than 1024 x 1024 pixels"
    );
    let mut total = 0.0_f64;
    let mut weight = 0u64;
    for px in img.pixels() {
        let [r, g, b, a] = px.0;
        if a >= 128 {
            total += 0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b);
            weight += 1;
        }
    }
    ensure!(weight > 0, "Checker artwork has no opaque pixels");
    Ok(total / weight as f64)
}

/// Lightweight metadata + gallery thumbnail for a discovered BGBlitz ZIP theme.
#[derive(Clone)]
pub struct BgBlitzThemeEntry {
    pub id: String,
    pub name: String,
    pub zip_path: PathBuf,
    pub metrics: BgBlitzMetrics,
    pub thumbnail_bg: Arc<RenderImage>,
    pub thumbnail_white_checker: Arc<RenderImage>,
    pub thumbnail_black_checker: Arc<RenderImage>,
}

/// Reason a BGBlitz `.zip` archive was skipped during directory discovery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BgBlitzThemeScanWarningKind {
    /// Another archive in the same directory shares this case-insensitive stem.
    DuplicateStem { existing_filename: String },
    /// Archive could not be opened, validated, or decoded.
    InvalidArchive { reason: String },
}

/// Non-fatal warning recorded when a single BGBlitz `.zip` file is skipped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BgBlitzThemeScanWarning {
    pub filename: String,
    pub kind: BgBlitzThemeScanWarningKind,
}

impl BgBlitzThemeScanWarning {
    pub fn summary(&self) -> String {
        match &self.kind {
            BgBlitzThemeScanWarningKind::DuplicateStem { existing_filename } => {
                format!("{} (duplicate of {existing_filename})", self.filename)
            }
            BgBlitzThemeScanWarningKind::InvalidArchive { reason } => {
                format!("{} ({reason})", self.filename)
            }
        }
    }
}

/// Outcome of scanning a BGBlitz themes directory: valid discovered themes plus
/// non-fatal warnings for any skipped corrupt or colliding `.zip` files.
#[derive(Clone, Default)]
pub struct BgBlitzThemeDiscovery {
    pub entries: Vec<BgBlitzThemeEntry>,
    pub warnings: Vec<BgBlitzThemeScanWarning>,
}

/// Fully decoded BGBlitz theme held in CPU RGBA memory before/during GPU upload.
#[derive(Clone)]
pub struct DecodedBgBlitzTheme {
    pub id: String,
    pub name: String,
    pub metrics: BgBlitzMetrics,
    pub background: RgbaImage,
    pub white_checkers: Vec<RgbaImage>,
    pub black_checkers: Vec<RgbaImage>,
    pub white_dice: [RgbaImage; 6],
    pub black_dice: [RgbaImage; 6],
    pub cubes: HashMap<String, RgbaImage>,
    pub numbers: HashMap<NumberOrientation, Vec<RgbaImage>>,
}

impl DecodedBgBlitzTheme {
    /// Generates a downscaled `~320×216` BGRA gallery thumbnail without keeping
    /// the full `1490×988`/`2062×1477` background texture in VRAM.
    pub fn build_gallery_entry(&self, zip_path: PathBuf) -> BgBlitzThemeEntry {
        let (bw, bh) = self.background.dimensions();
        let tw = GALLERY_THUMB_MAX_WIDTH.min(bw).max(1);
        let th = ((u64::from(bh) * u64::from(tw)) / u64::from(bw.max(1))) as u32;
        let thumb_bg = imageops::resize(
            &self.background,
            tw,
            th.max(1),
            imageops::FilterType::Triangle,
        );
        let thumb_w = imageops::resize(
            &self.white_checkers[0],
            48,
            48,
            imageops::FilterType::Triangle,
        );
        let thumb_b = imageops::resize(
            &self.black_checkers[0],
            48,
            48,
            imageops::FilterType::Triangle,
        );
        BgBlitzThemeEntry {
            id: self.id.clone(),
            name: self.name.clone(),
            zip_path,
            metrics: self.metrics.clone(),
            thumbnail_bg: render_image_from_rgba(thumb_bg),
            thumbnail_white_checker: render_image_from_rgba(thumb_w),
            thumbnail_black_checker: render_image_from_rgba(thumb_b),
        }
    }
}

/// GPU sprite paired with its intrinsic pixel dimensions `(width, height)`.
pub type SizedSprite = (Arc<RenderImage>, (f32, f32));

/// GPU-ready BGRA `RenderImage` bundle for an active BGBlitz theme.
pub struct BgBlitzGpuTheme {
    pub id: String,
    pub name: String,
    pub metrics: BgBlitzMetrics,
    /// Optional unflipped CPU RGBA buffer; dropped once uploaded / flipped so
    /// duplicate full-res (~12 MiB) RGBA buffers are not pinned in RAM.
    pub background_raw: Option<RgbaImage>,
    pub backgrounds: HashMap<(bool, bool), Arc<RenderImage>>,
    pub white_checkers: Vec<SizedSprite>,
    pub black_checkers: Vec<SizedSprite>,
    pub white_dice: [(Arc<RenderImage>, Arc<RenderImage>); 6],
    pub black_dice: [(Arc<RenderImage>, Arc<RenderImage>); 6],
    pub cubes: HashMap<String, SizedSprite>,
    pub numbers: HashMap<NumberOrientation, Arc<[SizedSprite]>>,
}

impl BgBlitzGpuTheme {
    pub fn from_decoded(decoded: DecodedBgBlitzTheme) -> Self {
        let mut backgrounds = HashMap::new();
        backgrounds.insert((false, false), render_image_from_rgba(decoded.background));

        let white_checkers = decoded
            .white_checkers
            .into_iter()
            .map(|img| {
                let dims = (img.width() as f32, img.height() as f32);
                (render_image_from_rgba(img), dims)
            })
            .collect();
        let black_checkers = decoded
            .black_checkers
            .into_iter()
            .map(|img| {
                let dims = (img.width() as f32, img.height() as f32);
                (render_image_from_rgba(img), dims)
            })
            .collect();
        let white_dice = decoded.white_dice.map(|img| {
            let dimmed = render_image_with_alpha(&img, 0.28);
            (render_image_from_rgba(img), dimmed)
        });
        let black_dice = decoded.black_dice.map(|img| {
            let dimmed = render_image_with_alpha(&img, 0.28);
            (render_image_from_rgba(img), dimmed)
        });
        let cubes = decoded
            .cubes
            .into_iter()
            .map(|(k, img)| {
                let dims = (img.width() as f32, img.height() as f32);
                (k, (render_image_from_rgba(img), dims))
            })
            .collect();
        let numbers = decoded
            .numbers
            .into_iter()
            .map(|(orient, images)| {
                let sprites = images.into_iter().map(|img| {
                    let dims = (img.width() as f32, img.height() as f32);
                    (render_image_from_rgba(img), dims)
                });
                (orient, sprites.collect())
            })
            .collect();

        Self {
            id: decoded.id,
            name: decoded.name,
            metrics: decoded.metrics,
            background_raw: None,
            backgrounds,
            white_checkers,
            black_checkers,
            white_dice,
            black_dice,
            cubes,
            numbers,
        }
    }

    /// Returns the background `RenderImage` matching `(flip_x, flip_y)`,
    /// creating and caching the flipped texture lazily on first request and
    /// dropping any retained `background_raw` buffer.
    pub fn background_for_flip(&mut self, flip_x: bool, flip_y: bool) -> Arc<RenderImage> {
        if let Some(existing) = self.backgrounds.get(&(flip_x, flip_y)) {
            return Arc::clone(existing);
        }
        let flipped = if let Some(raw) = self.background_raw.take() {
            render_image_flipped(&raw, flip_x, flip_y)
        } else {
            let base = self
                .backgrounds
                .get(&(false, false))
                .expect("base BGBlitz background missing");
            flip_render_image(base, flip_x, flip_y).unwrap_or_else(|| Arc::clone(base))
        };
        self.backgrounds
            .insert((flip_x, flip_y), Arc::clone(&flipped));
        flipped
    }

    /// Selects the cube face sprite for the given cube value and ownership.
    pub fn cube_sprite(
        &self,
        value: i32,
        owner: Option<u8>,
        pending: bool,
    ) -> Option<&(Arc<RenderImage>, (f32, f32))> {
        let face = if value == 1 {
            "64".to_string()
        } else {
            value.to_string()
        };
        if !pending
            && owner.is_none()
            && value == 1
            && let Some(right) = self.cubes.get("64_r")
        {
            return Some(right);
        }
        self.cubes.get(&face)
    }

    /// Collects every GPU `Arc<RenderImage>` owned by this theme so
    /// `cx.drop_image` can release them cleanly on LRU eviction.
    pub fn all_render_images(&self) -> Vec<Arc<RenderImage>> {
        let mut out = Vec::new();
        out.extend(self.backgrounds.values().cloned());
        out.extend(self.white_checkers.iter().map(|(img, _)| Arc::clone(img)));
        out.extend(self.black_checkers.iter().map(|(img, _)| Arc::clone(img)));
        for (full, dim) in &self.white_dice {
            out.push(Arc::clone(full));
            out.push(Arc::clone(dim));
        }
        for (full, dim) in &self.black_dice {
            out.push(Arc::clone(full));
            out.push(Arc::clone(dim));
        }
        out.extend(self.cubes.values().map(|(img, _)| Arc::clone(img)));
        for images in self.numbers.values() {
            for (img, _) in images.iter() {
                out.push(Arc::clone(img));
            }
        }
        out
    }
}

/// Parses and validates a single BGBlitz `.zip` theme directly in Rust with
/// bounded archive reads and image decoding.
pub fn load_bgblitz_zip(path: &Path) -> Result<DecodedBgBlitzTheme> {
    let meta = std::fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    ensure!(meta.len() <= MAX_ARCHIVE_BYTES, "ZIP exceeds 32 MiB");

    let slug = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    ensure!(
        neondojo_rules::options::valid_bgblitz_slug(&slug),
        "Theme ZIP name must contain only letters, digits, - or _"
    );

    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut archive = ZipArchive::new(file).context("invalid ZIP archive")?;

    let mut entries: HashMap<String, String> = HashMap::new();
    let mut total_expanded: u64 = 0;
    for idx in 0..archive.len() {
        let entry = archive.by_index(idx).context("read ZIP entry header")?;
        let name = entry.name().to_string();
        validate_archive_rel_path(&name)?;
        total_expanded = total_expanded.saturating_add(entry.size());
        ensure!(
            total_expanded <= MAX_EXPANDED_BYTES,
            "Expanded ZIP exceeds theme size limits"
        );
        if !entry.is_dir() {
            let key = name.to_ascii_lowercase();
            ensure!(
                entries.insert(key, name).is_none(),
                "Ambiguous archive filename"
            );
            ensure!(
                entries.len() <= MAX_ARCHIVE_ENTRIES,
                "Expanded ZIP exceeds theme size limits"
            );
        }
    }

    // Locate the single <theme> XML descriptor (ignoring outer <themes> index).
    let mut theme_defs: Vec<(String, ParsedThemeXml)> = Vec::new();
    let mut xml_names: Vec<String> = entries
        .values()
        .filter(|name| name.to_ascii_lowercase().ends_with(".xml"))
        .cloned()
        .collect();
    xml_names.sort();

    let mut remaining_budget: u64 = MAX_EXPANDED_BYTES;
    for xml_name in xml_names {
        let data = read_zip_entry_capped(
            &mut archive,
            &xml_name,
            MAX_XML_BYTES,
            &mut remaining_budget,
        )?;
        if let Some(parsed) = parse_theme_xml(&data)? {
            theme_defs.push((xml_name, parsed));
        }
    }
    ensure!(
        theme_defs.len() == 1,
        "ZIP must contain exactly one theme definition"
    );
    let (def_name, xml) = theme_defs.pop().unwrap();
    let base_dir = def_name.rsplit_once('/').map_or("", |(dir, _)| dir);

    ensure!(
        matches!(xml.numbers_type.as_str(), "oneImage" | "twoImage")
            && xml.dice_type == "sixImage"
            && xml.cube_type == "sixImage",
        "Expected one- or two-image numbers and separate dice/cube images"
    );

    let mut remaining_rgba_bytes = 512_u64 * 1024 * 1024;
    let mut load_img = |rel_name: &str,
                        checker: bool,
                        optional: bool|
     -> Result<Option<RgbaImage>> {
        validate_archive_rel_path(rel_name)?;
        let requested = if base_dir.is_empty() {
            rel_name.to_string()
        } else {
            format!("{base_dir}/{rel_name}")
        };
        let Some(actual) = entries.get(&requested.to_ascii_lowercase()) else {
            if optional {
                return Ok(None);
            }
            bail!("Missing image: {requested}");
        };
        let ext = Path::new(actual)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        ensure!(
            matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif"),
            "Unsupported image extension: {actual}"
        );
        let bytes = read_zip_entry_capped(
            &mut archive,
            actual,
            MAX_EXPANDED_BYTES as usize,
            &mut remaining_budget,
        )?;
        let reader = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()?;
        let format = reader.format();
        ensure!(
            matches!(
                format,
                Some(image::ImageFormat::Png | image::ImageFormat::Gif | image::ImageFormat::Jpeg)
            ),
            "Only PNG, GIF and JPEG theme artwork is supported"
        );
        ensure!(
            !checker || format != Some(image::ImageFormat::Jpeg),
            "Checker artwork must be PNG or GIF"
        );
        let (w, h) = reader.into_dimensions()?;
        ensure!(
            w > 0 && w <= MAX_IMAGE_DIM && h > 0 && h <= MAX_IMAGE_DIM,
            "Image dimensions outside 1..=8192"
        );
        let pixels = u64::from(w) * u64::from(h);
        ensure!(
            !checker || pixels <= MAX_CHECKER_PIXELS,
            "Checker artwork has more than 1024 x 1024 pixels"
        );
        remaining_rgba_bytes = remaining_rgba_bytes
            .checked_sub(4 * pixels)
            .context("Decoded theme artwork exceeds 512 MiB")?;
        let decoded = decode_theme_image(&bytes, actual)?;
        Ok(Some(decoded))
    };

    let background = load_img(&xml.background_name, false, false)?
        .ok_or_else(|| anyhow!("Missing background image"))?;
    let bg_w = background.width() as f32;
    let bg_h = background.height() as f32;

    ensure!(
        xml.columns.len() == 15
            && xml
                .columns
                .iter()
                .all(|&c| c.is_finite() && c >= 0.0 && c < bg_w)
            && xml.columns.windows(2).all(|w| w[0] <= w[1]),
        "Expected 15 ordered checker column coordinates within the board"
    );
    let columns: [f32; 15] = xml
        .columns
        .try_into()
        .map_err(|_| anyhow!("Expected 15 checker columns"))?;

    let mut load_checker_variants = |pattern: &str| -> Result<Vec<RgbaImage>> {
        let cap = xml.checker_num_images.clamp(1, MAX_CHECKER_VARIANTS);
        let mut candidates = Vec::with_capacity(cap);
        candidates.push(pattern.replace('?', ""));
        for i in 2..=cap {
            let name = pattern.replace('?', &i.to_string());
            if !candidates.contains(&name) {
                candidates.push(name);
            }
        }
        let mut found = Vec::new();
        for name in candidates {
            if let Some(img) = load_img(&name, true, true)? {
                found.push(img);
            }
        }
        ensure!(!found.is_empty(), "Missing checker artwork");
        let first_dims = found[0].dimensions();
        ensure!(
            found.iter().all(|img| img.dimensions() == first_dims),
            "Checker variants must share dimensions"
        );
        Ok(found)
    };

    let red_checkers = load_checker_variants(&xml.checker_red)?;
    let green_checkers = load_checker_variants(&xml.checker_green)?;

    let red_lum = mean_opaque_luminance(&red_checkers[0])?;
    let green_lum = mean_opaque_luminance(&green_checkers[0])?;
    let green_is_white = green_lum > red_lum;

    let (white_checkers, black_checkers, white_dice_pat, black_dice_pat) = if green_is_white {
        (
            green_checkers,
            red_checkers,
            xml.dice_green.as_str(),
            xml.dice_red.as_str(),
        )
    } else {
        (
            red_checkers,
            green_checkers,
            xml.dice_red.as_str(),
            xml.dice_green.as_str(),
        )
    };

    let mut load_dice_set = |pattern: &str| -> Result<[RgbaImage; 6]> {
        let mut faces = Vec::with_capacity(6);
        for pip in 1..=6 {
            let img = load_img(&pattern.replace('?', &pip.to_string()), false, false)?
                .ok_or_else(|| anyhow!("Missing die face {pip}"))?;
            faces.push(img);
        }
        faces
            .try_into()
            .map_err(|_| anyhow!("Expected 6 die faces"))
    };
    let white_dice = load_dice_set(white_dice_pat)?;
    let black_dice = load_dice_set(black_dice_pat)?;

    let mut cubes = HashMap::new();
    for val in [2, 4, 8, 16, 32, 64] {
        let key = val.to_string();
        let img = load_img(&xml.cube_name.replace('?', &key), false, false)?
            .ok_or_else(|| anyhow!("Missing cube image {key}"))?;
        cubes.insert(key, img);
    }
    for side in ["64_l", "64_r"] {
        if let Some(img) = load_img(&xml.cube_name.replace('?', side), false, true)? {
            cubes.insert(side.to_string(), img);
        }
    }

    let mut numbers = HashMap::new();
    for orient in NumberOrientation::ALL {
        let pattern = xml
            .numbers
            .get(&orient)
            .ok_or_else(|| anyhow!("Missing number orientation {}", orient.as_str()))?;
        let names = match xml.numbers_type.as_str() {
            "oneImage" => vec![pattern.clone()],
            _ => vec![pattern.replace('?', "1"), pattern.replace('?', "2")],
        };
        let images = names
            .iter()
            .map(|name| {
                load_img(name, false, false)?
                    .with_context(|| format!("Missing number image {name}"))
            })
            .collect::<Result<Vec<_>>>()?;
        numbers.insert(orient, images);
    }

    let metrics = BgBlitzMetrics {
        bg_width: bg_w,
        bg_height: bg_h,
        columns,
        checker_offset_x: xml.checker_offset_x as f32,
        checker_offset_y: xml.checker_offset_y as f32,
        white_checker_size: (
            white_checkers[0].width() as f32,
            white_checkers[0].height() as f32,
        ),
        black_checker_size: (
            black_checkers[0].width() as f32,
            black_checkers[0].height() as f32,
        ),
        white_die_size: (white_dice[0].width() as f32, white_dice[0].height() as f32),
        black_die_size: (black_dice[0].width() as f32, black_dice[0].height() as f32),
        dice_left_x: xml.dice_left_x as f32,
        dice_right_x: xml.dice_right_x as f32,
        cube_left_x: xml.cube_left_x as f32,
        cube_right_x: xml.cube_right_x as f32,
        cube_offset_y: xml.cube_offset_y as f32,
        cube_centered_y: xml.cube_centered_y as f32,
        numbers_x: xml.numbers_x as f32,
        numbers_y: [xml.numbers_y[0] as f32, xml.numbers_y[1] as f32],
    };

    Ok(DecodedBgBlitzTheme {
        id: format!("bgblitz:{slug}"),
        name: xml.display_name,
        metrics,
        background,
        white_checkers,
        black_checkers,
        white_dice,
        black_dice,
        cubes,
        numbers,
    })
}

/// Validate the exact bytes being installed, then publish without replacing any existing file.
pub fn import_bgblitz_theme(source: &Path, directory: &Path) -> Result<BgBlitzThemeEntry> {
    ensure!(
        source
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip")),
        "Expected a BGBlitz ZIP file"
    );
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    ensure!(
        neondojo_rules::options::valid_bgblitz_slug(&stem),
        "Invalid BGBlitz ZIP filename"
    );
    let file = File::open(source)?;
    ensure!(file.metadata()?.is_file(), "Expected a regular ZIP file");
    std::fs::create_dir_all(directory)?;
    let name = format!("{stem}.zip");
    for item in std::fs::read_dir(directory)? {
        ensure!(
            !item?
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(&name),
            "Theme already installed"
        );
    }
    let staging = tempfile::tempdir_in(directory)?;
    let staged = staging.path().join(&name);
    let mut copy = File::create(&staged)?;
    let size = std::io::copy(&mut file.take(MAX_ARCHIVE_BYTES + 1), &mut copy)?;
    ensure!(size <= MAX_ARCHIVE_BYTES, "ZIP exceeds 32 MiB");
    copy.sync_all()?;
    let theme = load_bgblitz_zip(&staged)?;
    let destination = directory.join(name);
    std::fs::hard_link(&staged, &destination)
        .context("install theme without replacing existing artwork")?;
    Ok(theme.build_gallery_entry(destination))
}

/// Scans `dir` for `*.zip` BGBlitz themes and returns valid gallery entries
/// sorted by filename alongside non-fatal warnings for any corrupt archives or
/// case-insensitive stem collisions.
pub fn discover_bgblitz_themes(dir: &Path) -> Result<BgBlitzThemeDiscovery> {
    if !dir.exists() {
        return Ok(BgBlitzThemeDiscovery::default());
    }
    let mut zips: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("read themes directory {}", dir.display()))?
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        })
        .collect();
    zips.sort();

    Ok(discover_bgblitz_zip_paths(zips))
}

fn discover_bgblitz_zip_paths(zips: Vec<PathBuf>) -> BgBlitzThemeDiscovery {
    let mut seen_stems = HashMap::<String, String>::new();
    let mut entries = Vec::with_capacity(zips.len());
    let mut warnings = Vec::new();

    for zip_path in zips {
        let filename = zip_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        let stem = zip_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();

        if let Some(existing_filename) = seen_stems.get(&stem) {
            tracing::warn!(
                filename = %filename,
                existing = %existing_filename,
                "skipping BGBlitz theme ZIP with case-insensitive stem collision"
            );
            warnings.push(BgBlitzThemeScanWarning {
                filename,
                kind: BgBlitzThemeScanWarningKind::DuplicateStem {
                    existing_filename: existing_filename.clone(),
                },
            });
            continue;
        }

        match load_bgblitz_zip(&zip_path) {
            Ok(decoded) => {
                seen_stems.insert(stem, filename);
                entries.push(decoded.build_gallery_entry(zip_path));
            }
            Err(err) => {
                tracing::warn!(
                    filename = %filename,
                    error = %err,
                    "skipping unreadable or invalid BGBlitz theme ZIP"
                );
                warnings.push(BgBlitzThemeScanWarning {
                    filename,
                    kind: BgBlitzThemeScanWarningKind::InvalidArchive {
                        reason: err.to_string(),
                    },
                });
            }
        }
    }

    BgBlitzThemeDiscovery { entries, warnings }
}

fn validate_archive_rel_path(path: &str) -> Result<()> {
    ensure!(
        !path.is_empty() && !path.starts_with('/') && !path.contains('\\'),
        "Unsafe archive path: {path}"
    );
    ensure!(
        !path.split('/').any(|part| part == ".."),
        "Unsafe archive path: {path}"
    );
    Ok(())
}

fn decode_theme_image(bytes: &[u8], actual: &str) -> Result<RgbaImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .with_context(|| format!("guess image format {actual}"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIM);
    limits.max_image_height = Some(MAX_IMAGE_DIM);
    limits.max_alloc = Some(u64::from(MAX_IMAGE_DIM) * u64::from(MAX_IMAGE_DIM) * 4);
    reader.limits(limits);
    let decoded = reader
        .decode()
        .with_context(|| format!("decode image {actual}"))?
        .to_rgba8();
    let (w, h) = decoded.dimensions();
    ensure!(
        w > 0 && w <= MAX_IMAGE_DIM && h > 0 && h <= MAX_IMAGE_DIM,
        "Image dimensions outside 1..=8192"
    );
    Ok(decoded)
}

fn read_zip_entry_capped(
    archive: &mut ZipArchive<File>,
    name: &str,
    max_bytes: usize,
    remaining_budget: &mut u64,
) -> Result<Vec<u8>> {
    let entry = archive
        .by_name(name)
        .with_context(|| format!("missing ZIP entry {name}"))?;
    let cap = (max_bytes as u64).min(*remaining_budget);
    let mut buf = Vec::new();
    entry
        .take(cap.saturating_add(1))
        .read_to_end(&mut buf)
        .with_context(|| format!("read ZIP entry {name}"))?;
    let read_len = buf.len() as u64;
    ensure!(
        read_len <= *remaining_budget,
        "Expanded ZIP exceeds theme size limits"
    );
    ensure!(
        buf.len() <= max_bytes,
        "ZIP entry exceeds size limit: {name}"
    );
    *remaining_budget -= read_len;
    Ok(buf)
}

struct ParsedThemeXml {
    display_name: String,
    background_name: String,
    numbers_type: String,
    numbers_x: i32,
    numbers_y: [i32; 2],
    numbers: HashMap<NumberOrientation, String>,
    checker_red: String,
    checker_green: String,
    checker_offset_x: i32,
    checker_offset_y: i32,
    checker_num_images: usize,
    columns: Vec<f32>,
    dice_type: String,
    dice_red: String,
    dice_green: String,
    dice_left_x: i32,
    dice_right_x: i32,
    cube_type: String,
    cube_name: String,
    cube_left_x: i32,
    cube_right_x: i32,
    cube_offset_y: i32,
    cube_centered_y: i32,
}

fn parse_theme_xml(data: &[u8]) -> Result<Option<ParsedThemeXml>> {
    ensure!(data.len() <= MAX_XML_BYTES, "Unsafe or oversized XML");
    let text = std::str::from_utf8(data).context("XML is not valid UTF-8")?;
    let upper = text.to_ascii_uppercase();
    ensure!(
        !upper.contains("<!DOCTYPE") && !upper.contains("<!ENTITY"),
        "Unsafe or oversized XML"
    );

    let mut reader = Reader::from_str(text);
    reader.config_mut().trim_text(true);

    let mut root_seen = false;
    let mut is_theme = false;
    let mut in_checker = false;
    let mut checker_text = String::new();

    let mut display_name = None;
    let mut bg_seen = false;
    let mut background_name = None;
    let mut numbers_type = String::new();
    let mut numbers_x = 0;
    let mut numbers_y = [0, 0];
    let mut numbers = HashMap::new();

    let mut checker_seen = false;
    let mut checker_red = None;
    let mut checker_green = None;
    let mut checker_offset_x = 0;
    let mut checker_offset_y = 0;
    let mut checker_num_images = 1usize;

    let mut dice_seen = false;
    let mut dice_type = String::new();
    let mut dice_red = None;
    let mut dice_green = None;
    let mut dice_left_x = 0;
    let mut dice_right_x = 0;

    let mut cube_seen = false;
    let mut cube_type = String::new();
    let mut cube_name = None;
    let mut cube_left_x = 0;
    let mut cube_right_x = 0;
    let mut cube_offset_y = 0;
    let mut cube_centered_y = 0;

    let parse_attrs = |e: &quick_xml::events::BytesStart<'_>| -> Result<HashMap<String, String>> {
        let mut map = HashMap::new();
        for attr in e.attributes() {
            let attr = attr.context("malformed XML attribute")?;
            let key = std::str::from_utf8(attr.key.as_ref())?.to_string();
            let val = attr
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)?
                .into_owned();
            map.insert(key, val);
        }
        Ok(map)
    };

    let parse_coord = |attrs: &HashMap<String, String>, key: &str, default: i32| -> Result<i32> {
        let val = match attrs.get(key) {
            Some(raw) => raw
                .trim()
                .parse::<i32>()
                .with_context(|| format!("invalid integer attribute {key}={raw}"))?,
            None => default,
        };
        ensure!(val.abs() <= MAX_COORD, "Theme coordinate exceeds limits");
        Ok(val)
    };

    loop {
        match reader.read_event().context("parse theme XML")? {
            Event::DocType(_) => bail!("Unsafe or oversized XML"),
            Event::Start(e) | Event::Empty(e) => {
                let tag = std::str::from_utf8(e.name().as_ref())?.to_string();
                let attrs = parse_attrs(&e)?;
                if !root_seen {
                    root_seen = true;
                    if tag != "theme" {
                        return Ok(None);
                    }
                    is_theme = true;
                    display_name = attrs.get("displayName").cloned();
                    continue;
                }
                match tag.as_str() {
                    "background" => {
                        bg_seen = true;
                        background_name = attrs.get("name").cloned();
                        numbers_type = attrs.get("numbersType").cloned().unwrap_or_default();
                        numbers_x = parse_coord(&attrs, "numbersXoff", 0)?;
                        numbers_y = [
                            parse_coord(&attrs, "numbersYoff", 0)?,
                            parse_coord(&attrs, "numbersYoff2", 0)?,
                        ];
                    }
                    "numbers" => {
                        if let (Some(kind), Some(name)) = (attrs.get("type"), attrs.get("name"))
                            && let Some(orient) = NumberOrientation::from_tag(kind)
                        {
                            numbers.insert(orient, name.clone());
                        }
                    }
                    "checker" => {
                        checker_seen = true;
                        checker_red = attrs.get("red").cloned();
                        checker_green = attrs.get("green").cloned();
                        checker_offset_x = parse_coord(&attrs, "offsetX", 0)?;
                        checker_offset_y = parse_coord(&attrs, "offsetY", 0)?;
                        let num = parse_coord(&attrs, "numImages", 1)?;
                        checker_num_images = num.max(1) as usize;
                        in_checker = true;
                    }
                    "dice" => {
                        dice_seen = true;
                        dice_type = attrs.get("type").cloned().unwrap_or_default();
                        dice_red = attrs.get("red").cloned();
                        dice_green = attrs.get("green").cloned();
                        dice_left_x = parse_coord(&attrs, "leftX", 0)?;
                        dice_right_x = parse_coord(&attrs, "rightX", 0)?;
                    }
                    "cube" => {
                        cube_seen = true;
                        cube_type = attrs.get("type").cloned().unwrap_or_default();
                        cube_name = attrs.get("name").cloned();
                        cube_left_x = parse_coord(&attrs, "leftX", 0)?;
                        cube_right_x = parse_coord(&attrs, "rightX", 0)?;
                        cube_offset_y = parse_coord(&attrs, "offsetY", 0)?;
                        cube_centered_y = parse_coord(&attrs, "centeredCubeYOffset", 0)?;
                    }
                    _ => {}
                }
            }
            Event::Text(e) if in_checker => {
                checker_text
                    .push_str(std::str::from_utf8(e.as_ref()).context("decode checker columns")?);
            }
            Event::End(e) => {
                if e.name().as_ref() == b"checker" {
                    in_checker = false;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    if !is_theme {
        return Ok(None);
    }
    ensure!(bg_seen, "Missing background definition");
    ensure!(checker_seen, "Missing checker definition");
    ensure!(dice_seen, "Missing dice definition");
    ensure!(cube_seen, "Missing cube definition");

    let columns: Vec<f32> = checker_text
        .split(',')
        .map(|s| {
            s.trim()
                .parse::<f32>()
                .with_context(|| format!("invalid checker column coordinate '{s}'"))
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(Some(ParsedThemeXml {
        display_name: display_name.ok_or_else(|| anyhow!("Missing displayName attribute"))?,
        background_name: background_name.ok_or_else(|| anyhow!("Missing background name"))?,
        numbers_type,
        numbers_x,
        numbers_y,
        numbers,
        checker_red: checker_red.ok_or_else(|| anyhow!("Missing checker red attribute"))?,
        checker_green: checker_green.ok_or_else(|| anyhow!("Missing checker green attribute"))?,
        checker_offset_x,
        checker_offset_y,
        checker_num_images,
        columns,
        dice_type,
        dice_red: dice_red.ok_or_else(|| anyhow!("Missing dice red attribute"))?,
        dice_green: dice_green.ok_or_else(|| anyhow!("Missing dice green attribute"))?,
        dice_left_x,
        dice_right_x,
        cube_type,
        cube_name: cube_name.ok_or_else(|| anyhow!("Missing cube name attribute"))?,
        cube_left_x,
        cube_right_x,
        cube_offset_y,
        cube_centered_y,
    }))
}

/// Quantized built-in surface cache key `(theme, bucket_w, bucket_h)`.
pub type SurfaceBucketKey = (BuiltInThemeId, u32, u32);

/// Result of a non-blocking surface lookup: nearest cached image plus optional
/// off-thread rasterization request for the exact bucket.
pub type SurfaceLookup = (Option<Arc<RenderImage>>, Option<SurfaceBucketKey>);

/// Request to flip a BGBlitz background texture off the UI thread.
pub struct BgBlitzFlipRequest {
    pub theme_id: String,
    pub flip_x: bool,
    pub flip_y: bool,
    pub base_bg: Arc<RenderImage>,
}

/// Six `(full, dimmed)` GPU die sprites (`1..=6`) for a built-in dice set.
pub type BuiltInDiceSet = [(Arc<RenderImage>, Arc<RenderImage>); 6];

/// GPU texture & sprite cache managing built-in WebPs, quantized `resvg`
/// surface textures, BGBlitz gallery thumbnails, and LRU-evicted full BGBlitz
/// themes (`cx.drop_image`).
pub struct ThemeAtlasCache {
    themes_dir: Option<PathBuf>,
    max_resident_bgblitz: usize,
    /// Built-in 1360×940 3D board textures keyed by `(theme, flip_x, flip_y)`.
    builtin_boards: HashMap<(BuiltInThemeId, bool, bool), Arc<RenderImage>>,
    /// Built-in 6-variant checker sprites keyed by `(theme, is_white)`.
    builtin_checkers: HashMap<(BuiltInThemeId, bool), [Arc<RenderImage>; 6]>,
    /// Built-in 6-face doubling cube sprites keyed by `theme` (`[2, 4, 8, 16, 32, 64]`).
    builtin_cubes: HashMap<BuiltInThemeId, [Arc<RenderImage>; 6]>,
    /// Built-in 6-face `(full, dimmed)` die sprites keyed by `(theme, is_white)`.
    builtin_dice: HashMap<(BuiltInThemeId, bool), BuiltInDiceSet>,
    /// Quantized `resvg` surface textures keyed by `(theme, bucket_w, bucket_h)`.
    surface_rasters: HashMap<(BuiltInThemeId, u32, u32), Arc<RenderImage>>,
    surface_lru: VecDeque<(BuiltInThemeId, u32, u32)>,
    surface_in_flight: HashSet<(BuiltInThemeId, u32, u32)>,
    /// Discovered BGBlitz ZIP index (thumbnails + paths).
    bgblitz_catalog: HashMap<String, BgBlitzThemeEntry>,
    bgblitz_catalog_order: Vec<String>,
    /// Non-fatal warnings from the most recent BGBlitz theme directory scan.
    bgblitz_scan_warnings: Vec<BgBlitzThemeScanWarning>,
    // Disk scans started before a local install or removal can finish afterward.
    locally_managed: HashSet<String>,
    /// Full-resolution GPU-resident BGBlitz themes + LRU queue.
    bgblitz_gpu: HashMap<String, BgBlitzGpuTheme>,
    bgblitz_lru: VecDeque<String>,
    bgblitz_in_flight: HashSet<String>,
    bgblitz_flip_in_flight: HashSet<(String, bool, bool)>,
    /// Evicted `RenderImage`s waiting to be dropped via `cx.drop_image`.
    pending_drops: Vec<Arc<RenderImage>>,
}

impl Default for ThemeAtlasCache {
    fn default() -> Self {
        Self::new(None, DEFAULT_MAX_RESIDENT_BGBLITZ)
    }
}

impl ThemeAtlasCache {
    pub fn new(themes_dir: Option<PathBuf>, max_resident_bgblitz: usize) -> Self {
        Self {
            themes_dir,
            max_resident_bgblitz: max_resident_bgblitz.max(1),
            builtin_boards: HashMap::new(),
            builtin_checkers: HashMap::new(),
            builtin_cubes: HashMap::new(),
            builtin_dice: HashMap::new(),
            surface_rasters: HashMap::new(),
            surface_lru: VecDeque::new(),
            surface_in_flight: HashSet::new(),
            bgblitz_catalog: HashMap::new(),
            bgblitz_catalog_order: Vec::new(),
            bgblitz_scan_warnings: Vec::new(),
            locally_managed: HashSet::new(),
            bgblitz_gpu: HashMap::new(),
            bgblitz_lru: VecDeque::new(),
            bgblitz_in_flight: HashSet::new(),
            bgblitz_flip_in_flight: HashSet::new(),
            pending_drops: Vec::new(),
        }
    }

    /// Scans `self.themes_dir` (if configured) and populates gallery thumbnails.
    pub fn scan_bgblitz_dir(&mut self) -> Result<usize> {
        let Some(dir) = self.themes_dir.clone() else {
            return Ok(0);
        };
        let discovery = discover_bgblitz_themes(&dir)?;
        self.set_bgblitz_entries(discovery.entries);
        self.bgblitz_scan_warnings = discovery.warnings;
        Ok(self.bgblitz_catalog_order.len())
    }

    pub fn set_bgblitz_scan_warnings(&mut self, warnings: Vec<BgBlitzThemeScanWarning>) {
        self.bgblitz_scan_warnings = warnings;
    }

    pub fn bgblitz_scan_warnings(&self) -> &[BgBlitzThemeScanWarning] {
        &self.bgblitz_scan_warnings
    }

    /// Replaces the discovered BGBlitz gallery catalog (e.g. from a background scan).
    pub fn set_bgblitz_entries(&mut self, entries: Vec<BgBlitzThemeEntry>) {
        self.bgblitz_catalog.clear();
        self.bgblitz_catalog_order.clear();
        for entry in entries {
            self.bgblitz_catalog_order.push(entry.id.clone());
            self.bgblitz_catalog.insert(entry.id.clone(), entry);
        }
    }

    pub fn merge_bgblitz_entries(&mut self, entries: Vec<BgBlitzThemeEntry>) {
        for entry in entries {
            if !self.locally_managed.contains(&entry.id) {
                self.bgblitz_catalog
                    .entry(entry.id.clone())
                    .or_insert(entry);
            }
        }
        self.bgblitz_catalog_order = self.bgblitz_catalog.keys().cloned().collect();
        self.bgblitz_catalog_order.sort();
    }

    pub fn install_bgblitz_entry(&mut self, entry: BgBlitzThemeEntry) {
        self.remove_bgblitz_entry(&entry.id);
        self.bgblitz_catalog_order.push(entry.id.clone());
        self.bgblitz_catalog_order.sort();
        self.bgblitz_catalog.insert(entry.id.clone(), entry);
    }

    pub fn remove_bgblitz_entry(&mut self, id: &str) {
        self.locally_managed.insert(id.to_owned());
        self.bgblitz_catalog_order.retain(|key| key != id);
        self.bgblitz_lru.retain(|key| key != id);
        if let Some(entry) = self.bgblitz_catalog.remove(id) {
            self.pending_drops.extend([
                entry.thumbnail_bg,
                entry.thumbnail_white_checker,
                entry.thumbnail_black_checker,
            ]);
        }
        if let Some(gpu) = self.bgblitz_gpu.remove(id) {
            self.pending_drops.extend(gpu.all_render_images());
        }
    }

    pub fn themes_dir(&self) -> Option<&Path> {
        self.themes_dir.as_deref()
    }

    /// Registers an already-decoded BGBlitz theme directly (e.g. loaded off the
    /// UI thread via `cx.background_executor()`).
    pub fn insert_bgblitz_decoded(
        &mut self,
        decoded: DecodedBgBlitzTheme,
        source: &BgBlitzThemeEntry,
    ) {
        let id = decoded.id.clone();
        self.bgblitz_in_flight.remove(&source.id);
        if !self
            .bgblitz_catalog
            .get(&id)
            .is_some_and(|current| Arc::ptr_eq(&current.thumbnail_bg, &source.thumbnail_bg))
        {
            return;
        }
        let gpu = BgBlitzGpuTheme::from_decoded(decoded);
        if let Some(old) = self.bgblitz_gpu.insert(id.clone(), gpu) {
            self.pending_drops.extend(old.all_render_images());
        }
        self.touch_bgblitz_lru(&id);
    }

    /// Returns a GPU-resident BGBlitz theme if already decoded, without ever
    /// blocking on ZIP I/O on the UI thread.
    pub fn get_bgblitz_cached_mut(&mut self, id: &str) -> Option<&mut BgBlitzGpuTheme> {
        if !id.starts_with("bgblitz:") || !self.bgblitz_gpu.contains_key(id) {
            return None;
        }
        self.touch_bgblitz_lru(id);
        self.bgblitz_gpu.get_mut(id)
    }

    /// Claims a background decode job for `id` if it is cataloged, not yet
    /// resident in GPU memory, and not already being decoded off-thread.
    pub fn take_bgblitz_load_request(&mut self, id: &str) -> Option<BgBlitzThemeEntry> {
        if !id.starts_with("bgblitz:")
            || self.bgblitz_gpu.contains_key(id)
            || self.bgblitz_in_flight.contains(id)
        {
            return None;
        }
        let entry = self.bgblitz_catalog.get(id)?.clone();
        self.bgblitz_in_flight.insert(id.to_string());
        Some(entry)
    }

    /// Releases an in-flight background decode reservation after an I/O or parse error.
    pub fn mark_bgblitz_load_failed(&mut self, id: &str) {
        self.bgblitz_in_flight.remove(id);
    }

    /// Decodes a BGBlitz ZIP archive off the UI thread and returns the decoded
    /// payload ready to commit via [`Self::insert_bgblitz_decoded`].
    pub fn decode_bgblitz_background(zip_path: &Path) -> Result<DecodedBgBlitzTheme> {
        load_bgblitz_zip(zip_path)
    }

    /// Non-blocking lookup for a BGBlitz background texture at `(flip_x, flip_y)`.
    ///
    /// If the flipped variant is not cached yet, returns the unflipped `(false, false)`
    /// texture as an immediate placeholder along with a [`BgBlitzFlipRequest`] so
    /// the caller can perform the `2062×1477` flip on `cx.background_executor()`
    /// without blocking under `atlas.lock()`.
    pub fn lookup_or_request_bgblitz_background(
        &mut self,
        id: &str,
        flip_x: bool,
        flip_y: bool,
    ) -> (Option<Arc<RenderImage>>, Option<BgBlitzFlipRequest>) {
        let Some(gpu) = self.bgblitz_gpu.get(id) else {
            return (None, None);
        };
        if let Some(exact) = gpu.backgrounds.get(&(flip_x, flip_y)) {
            return (Some(Arc::clone(exact)), None);
        }
        let base = gpu.backgrounds.get(&(false, false)).cloned();
        let request = base.as_ref().and_then(|base_bg| {
            if self
                .bgblitz_flip_in_flight
                .insert((id.to_string(), flip_x, flip_y))
            {
                Some(BgBlitzFlipRequest {
                    theme_id: id.to_string(),
                    flip_x,
                    flip_y,
                    base_bg: Arc::clone(base_bg),
                })
            } else {
                None
            }
        });
        (base, request)
    }

    /// Commits a flipped BGBlitz background computed off the UI thread and
    /// ensures `background_raw` is dropped so duplicate full-res RGBA buffers
    /// are never pinned in RAM.
    pub fn insert_bgblitz_flipped_background(
        &mut self,
        id: &str,
        flip_x: bool,
        flip_y: bool,
        image: Arc<RenderImage>,
    ) {
        self.bgblitz_flip_in_flight
            .remove(&(id.to_string(), flip_x, flip_y));
        if let Some(gpu) = self.bgblitz_gpu.get_mut(id) {
            gpu.background_raw = None;
            if let Some(old) = gpu.backgrounds.insert((flip_x, flip_y), image) {
                self.pending_drops.push(old);
            }
        } else {
            self.pending_drops.push(image);
        }
    }

    /// Releases an in-flight BGBlitz background flip reservation after failure.
    pub fn mark_bgblitz_flip_failed(&mut self, id: &str, flip_x: bool, flip_y: bool) {
        self.bgblitz_flip_in_flight
            .remove(&(id.to_string(), flip_x, flip_y));
    }

    /// Returns all discovered BGBlitz gallery entries in canonical order.
    pub fn bgblitz_entries(&self) -> Vec<&BgBlitzThemeEntry> {
        self.bgblitz_catalog_order
            .iter()
            .filter_map(|id| self.bgblitz_catalog.get(id))
            .collect()
    }

    pub fn bgblitz_entry(&self, id: &str) -> Option<&BgBlitzThemeEntry> {
        self.bgblitz_catalog.get(id)
    }

    pub fn resident_bgblitz_count(&self) -> usize {
        self.bgblitz_gpu.len()
    }

    /// Ensures the requested BGBlitz theme is loaded in GPU memory (synchronously
    /// from its ZIP if cataloged), returning `None` if unavailable.
    pub fn get_or_load_bgblitz(&mut self, id: &str) -> Option<&mut BgBlitzGpuTheme> {
        if !id.starts_with("bgblitz:") {
            return None;
        }
        if !self.bgblitz_gpu.contains_key(id) {
            let zip_path = self.bgblitz_catalog.get(id)?.zip_path.clone();
            match load_bgblitz_zip(&zip_path) {
                Ok(decoded) => {
                    let gpu = BgBlitzGpuTheme::from_decoded(decoded);
                    self.bgblitz_gpu.insert(id.to_string(), gpu);
                }
                Err(err) => {
                    tracing::warn!("failed to load BGBlitz theme {id}: {err:#}");
                    return None;
                }
            }
        }
        self.touch_bgblitz_lru(id);
        self.bgblitz_gpu.get_mut(id)
    }

    /// Returns the `BoardGeometry` for a theme ID (falling back to `BuiltIn` if
    /// an archive theme is unavailable).
    pub fn geometry_for(&mut self, board_theme_id: &str) -> BoardGeometry {
        if let Some(gpu) = self.get_or_load_bgblitz(board_theme_id) {
            BoardGeometry::BgBlitz(gpu.metrics.clone())
        } else {
            BoardGeometry::BuiltIn
        }
    }

    /// Returns the 1360×940 3D WebP board texture for any built-in theme,
    /// decoded lazily once and flipped on demand for `(flip_x, flip_y)`.
    pub fn builtin_board(
        &mut self,
        theme: BuiltInThemeId,
        flip_x: bool,
        flip_y: bool,
    ) -> Option<Arc<RenderImage>> {
        let key = (theme, flip_x, flip_y);
        if let Some(existing) = self.builtin_boards.get(&key) {
            return Some(Arc::clone(existing));
        }
        let base_key = (theme, false, false);
        let base = if let Some(existing) = self.builtin_boards.get(&base_key) {
            Arc::clone(existing)
        } else {
            let decoded = image::load_from_memory(theme.board_webp()).ok()?.to_rgba8();
            let img = render_image_from_rgba(decoded);
            self.builtin_boards.insert(base_key, Arc::clone(&img));
            img
        };
        if !flip_x && !flip_y {
            return Some(base);
        }
        let flipped = flip_render_image(&base, flip_x, flip_y)?;
        self.builtin_boards.insert(key, Arc::clone(&flipped));
        Some(flipped)
    }

    /// Returns the 6 3D WebP checker sprite variants for any built-in theme,
    /// decoding lazily once.
    pub fn builtin_checkers(
        &mut self,
        theme: BuiltInThemeId,
        white: bool,
    ) -> Option<&[Arc<RenderImage>; 6]> {
        if let Entry::Vacant(slot) = self.builtin_checkers.entry((theme, white)) {
            let bytes = theme.checker_webps(white);
            let mut decoded = Vec::with_capacity(6);
            for b in bytes {
                let img = image::load_from_memory(b).ok()?.to_rgba8();
                decoded.push(render_image_from_rgba(img));
            }
            let arr: [Arc<RenderImage>; 6] = decoded.try_into().ok()?;
            slot.insert(arr);
        }
        self.builtin_checkers.get(&(theme, white))
    }

    /// Returns the pre-rendered 3D WebP doubling cube face for `cube_value`
    /// (`1 | 64` → `64`, `2..=32` → exact face).
    pub fn builtin_cube_face(
        &mut self,
        theme: BuiltInThemeId,
        cube_value: i32,
    ) -> Option<Arc<RenderImage>> {
        if let Entry::Vacant(slot) = self.builtin_cubes.entry(theme) {
            let bytes = theme.cube_face_webps();
            let mut decoded = Vec::with_capacity(6);
            for b in bytes {
                let img = image::load_from_memory(b).ok()?.to_rgba8();
                decoded.push(render_image_from_rgba(img));
            }
            let arr: [Arc<RenderImage>; 6] = decoded.try_into().ok()?;
            slot.insert(arr);
        }
        let idx = BuiltInThemeId::cube_face_index(cube_value);
        self.builtin_cubes
            .get(&theme)
            .map(|faces| Arc::clone(&faces[idx]))
    }

    /// Returns the default `64` WebP doubling cube face for any built-in theme.
    pub fn builtin_cube(&mut self, theme: BuiltInThemeId) -> Option<Arc<RenderImage>> {
        self.builtin_cube_face(theme, 64)
    }

    /// Returns the 6 `(full, dimmed)` 3D WebP die faces (`1..=6`) for any
    /// built-in theme, decoding lazily once.
    pub fn builtin_dice(&mut self, theme: BuiltInThemeId, white: bool) -> Option<&BuiltInDiceSet> {
        if let Entry::Vacant(slot) = self.builtin_dice.entry((theme, white)) {
            let bytes = theme.dice_face_webps(white);
            let mut decoded = Vec::with_capacity(6);
            for b in bytes {
                let img = image::load_from_memory(b).ok()?.to_rgba8();
                let dimmed = render_image_with_alpha(&img, 0.28);
                decoded.push((render_image_from_rgba(img), dimmed));
            }
            let arr: BuiltInDiceSet = decoded.try_into().ok()?;
            slot.insert(arr);
        }
        self.builtin_dice.get(&(theme, white))
    }

    /// Returns a quantized `resvg`-rasterized surface `RenderImage` for a
    /// textured built-in theme using the pre-parsed `usvg::Tree`, caching up to
    /// 8 `(theme, bucket_w, bucket_h)` entries and queuing older ones for
    /// `cx.drop_image`.
    pub fn builtin_surface(
        &mut self,
        theme: BuiltInThemeId,
        pixel_width: u32,
        pixel_height: u32,
    ) -> Option<Arc<RenderImage>> {
        let tree = parsed_builtin_surface_tree(theme)?;
        let key = (
            theme,
            quantize_surface_dim(pixel_width),
            quantize_surface_dim(pixel_height),
        );
        if !self.surface_rasters.contains_key(&key) {
            let rendered = rasterize_surface_tree(&tree, key.1, key.2).ok()?;
            self.insert_builtin_surface(key.0, key.1, key.2, rendered);
        }
        self.surface_rasters.get(&key).cloned()
    }

    /// Looks up a cached quantized surface texture without running `resvg` on
    /// the UI thread. When the exact size bucket is absent, returns the nearest
    /// cached bucket for `theme` (if any) and optionally claims an off-thread
    /// rasterization request `(theme, bucket_w, bucket_h)` for the missing bucket.
    pub fn lookup_or_request_builtin_surface(
        &mut self,
        theme: BuiltInThemeId,
        pixel_width: u32,
        pixel_height: u32,
    ) -> SurfaceLookup {
        if theme.surface_svg().is_none() {
            return (None, None);
        }
        let key = (
            theme,
            quantize_surface_dim(pixel_width),
            quantize_surface_dim(pixel_height),
        );
        if let Some(exact) = self.surface_rasters.get(&key) {
            return (Some(Arc::clone(exact)), None);
        }
        let nearest = self
            .surface_rasters
            .iter()
            .filter(|((t, _, _), _)| *t == theme)
            .min_by_key(|((_, w, h), _)| {
                let dw = w.abs_diff(key.1) as u64;
                let dh = h.abs_diff(key.2) as u64;
                dw * dw + dh * dh
            })
            .map(|(_, img)| Arc::clone(img));
        let request = if self.surface_in_flight.insert(key) {
            Some(key)
        } else {
            None
        };
        (nearest, request)
    }

    /// Commits a surface rasterized off the UI thread into the LRU surface cache.
    pub fn insert_builtin_surface(
        &mut self,
        theme: BuiltInThemeId,
        bucket_w: u32,
        bucket_h: u32,
        image: Arc<RenderImage>,
    ) {
        let key = (theme, bucket_w, bucket_h);
        self.surface_in_flight.remove(&key);
        if let Some(old) = self.surface_rasters.insert(key, image) {
            self.pending_drops.push(old);
        }
        self.surface_lru.retain(|existing| existing != &key);
        self.surface_lru.push_back(key);
        while self.surface_lru.len() > 8 {
            if let Some(evicted) = self.surface_lru.pop_front()
                && evicted != key
                && let Some(img) = self.surface_rasters.remove(&evicted)
            {
                self.pending_drops.push(img);
            }
        }
    }

    /// Releases an in-flight surface raster reservation if rasterization fails.
    pub fn mark_builtin_surface_failed(
        &mut self,
        theme: BuiltInThemeId,
        bucket_w: u32,
        bucket_h: u32,
    ) {
        self.surface_in_flight.remove(&(theme, bucket_w, bucket_h));
    }

    /// Evicts any queued GPU textures via GPUI's `cx.drop_image(img, window)` so
    /// switching themes or resizing never leaks Metal atlas pages.
    pub fn flush_evictions(&mut self, mut window: Option<&mut Window>, cx: &mut App) -> usize {
        let count = self.pending_drops.len();
        for img in self.pending_drops.drain(..) {
            cx.drop_image(img, window.as_deref_mut());
        }
        count
    }

    /// Number of evicted textures awaiting `flush_evictions`.
    pub fn pending_drop_count(&self) -> usize {
        self.pending_drops.len()
    }

    fn touch_bgblitz_lru(&mut self, id: &str) {
        self.bgblitz_lru.retain(|existing| existing != id);
        self.bgblitz_lru.push_back(id.to_string());
        while self.bgblitz_lru.len() > self.max_resident_bgblitz {
            if let Some(evicted_id) = self.bgblitz_lru.pop_front()
                && evicted_id != id
                && let Some(old) = self.bgblitz_gpu.remove(&evicted_id)
            {
                self.pending_drops.extend(old.all_render_images());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn rgba_to_bgra_swaps_red_and_blue_preserving_green_and_alpha() {
        let mut buf = vec![0x11, 0x22, 0x33, 0xFF, 0xAA, 0xBB, 0xCC, 0x40];
        rgba_to_bgra(&mut buf);
        assert_eq!(buf, vec![0x33, 0x22, 0x11, 0xFF, 0xCC, 0xBB, 0xAA, 0x40]);
    }

    #[test]
    fn all_builtin_themes_produce_cached_gallery_assets() {
        for theme in BuiltInThemeId::ALL {
            let assets = builtin_gallery_assets(theme);
            assert!(
                assets.board.is_some(),
                "gallery board missing for {theme:?}"
            );
            assert!(
                assets.white_checker.is_some(),
                "gallery white checker missing for {theme:?}"
            );
            assert!(
                assets.black_checker.is_some(),
                "gallery black checker missing for {theme:?}"
            );
            assert!(assets.cube.is_some(), "gallery cube missing for {theme:?}");
            assert!(
                assets.white_dice_3.is_some() && assets.white_dice_2.is_some(),
                "gallery dice missing for {theme:?}"
            );
        }
    }

    #[test]
    fn all_builtin_themes_decode_boards_checkers_cubes_and_dice() {
        let mut cache = ThemeAtlasCache::default();
        for theme in BuiltInThemeId::ALL {
            assert_eq!(BuiltInThemeId::parse(theme.as_str()), Some(theme));
            let board = cache
                .builtin_board(theme, false, false)
                .expect("3D board webp decodes");
            assert!(board.as_bytes(0).is_some());
            assert!(cache.builtin_board(theme, true, false).is_some());
            assert!(cache.builtin_checkers(theme, true).is_some());
            assert!(cache.builtin_checkers(theme, false).is_some());
            for val in [1, 2, 4, 8, 16, 32, 64] {
                assert!(
                    cache.builtin_cube_face(theme, val).is_some(),
                    "cube face {val} missing for {theme:?}"
                );
            }
            assert!(cache.builtin_dice(theme, true).is_some());
            assert!(cache.builtin_dice(theme, false).is_some());
        }
    }

    #[test]
    fn dice_theme_resolution_handles_match_board_follow_checkers_and_explicit() {
        let cfg = BoardThemeConfig {
            board_theme: "terra-rossa".into(),
            checker_theme: Some("ion".into()),
            cube_theme: None,
            dice_theme: Some(MATCH_BOARD_DICE.into()),
            ..Default::default()
        };
        assert_eq!(cfg.resolved_checker_id(), "ion");
        assert_eq!(cfg.resolved_cube_id(), "terra-rossa");
        assert_eq!(cfg.resolved_dice_id(), "terra-rossa");

        let follow_checkers = BoardThemeConfig {
            dice_theme: None,
            ..cfg.clone()
        };
        assert_eq!(follow_checkers.resolved_dice_id(), "ion");

        let explicit = BoardThemeConfig {
            dice_theme: Some("forest".into()),
            ..cfg
        };
        assert_eq!(explicit.resolved_dice_id(), "forest");
    }

    #[test]
    fn builtin_board_themes_match_shared_options() {
        let shared = neondojo_rules::options::board_themes();
        let enum_ids: Vec<&str> = BuiltInThemeId::ALL.iter().map(|t| t.as_str()).collect();
        assert_eq!(enum_ids, shared);
    }

    #[test]
    fn move_preview_arrow_colors_match_shared_options_and_clamp_opacity() {
        let shared = neondojo_rules::options::move_preview_arrow_colors();
        let enum_ids: Vec<&str> = MovePreviewArrowColor::ALL
            .iter()
            .map(|c| c.as_str())
            .collect();
        assert_eq!(enum_ids, shared);
        assert_eq!(
            BoardThemeConfig::default().resolved_move_preview_arrow_color(),
            MovePreviewArrowColor::Orange
        );
        assert!(
            (BoardThemeConfig::default().resolved_move_preview_arrow_opacity() - 1.0).abs() < 1e-6
        );
        let custom = BoardThemeConfig {
            move_preview_arrow_color: "unknown".into(),
            move_preview_arrow_opacity: 5,
            ..Default::default()
        };
        assert_eq!(
            custom.resolved_move_preview_arrow_color(),
            MovePreviewArrowColor::Orange
        );
        assert!((custom.resolved_move_preview_arrow_opacity() - 0.2).abs() < 1e-6);
    }

    #[test]
    fn bgblitz_zip_loader_rejects_traversal_doctype_and_oversized_coords() {
        let dir = tempfile::tempdir().unwrap();

        // 1. Path traversal inside ZIP.
        let bad_path = dir.path().join("traversal.zip");
        {
            let file = File::create(&bad_path).unwrap();
            let mut z = zip::ZipWriter::new(file);
            z.start_file("../evil.xml", SimpleFileOptions::default())
                .unwrap();
            z.write_all(b"<theme/>").unwrap();
            z.finish().unwrap();
        }
        assert!(load_bgblitz_zip(&bad_path).is_err());

        // 2. XML DOCTYPE / ENTITY rejection.
        let xxe_path = dir.path().join("xxe.zip");
        {
            let file = File::create(&xxe_path).unwrap();
            let mut z = zip::ZipWriter::new(file);
            z.start_file("theme.xml", SimpleFileOptions::default())
                .unwrap();
            z.write_all(b"<!DOCTYPE theme [<!ENTITY x \"a\">]><theme displayName=\"X\"/>")
                .unwrap();
            z.finish().unwrap();
        }
        assert!(load_bgblitz_zip(&xxe_path).is_err());

        // 3. Invalid filename slug.
        let bad_slug = dir.path().join("bad name!.zip");
        File::create(&bad_slug).unwrap();
        assert!(load_bgblitz_zip(&bad_slug).is_err());
    }

    #[test]
    fn decode_theme_image_rejects_oversized_dimensions_before_allocation() {
        // Minimal PNG with a forged IHDR claiming 9000x9000 pixels (exceeds MAX_IMAGE_DIM = 8192).
        // With pre-decode image::Limits, decoding fails immediately without allocating ~324 MiB.
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(b"IHDR");
        ihdr.extend_from_slice(&9_000u32.to_be_bytes());
        ihdr.extend_from_slice(&9_000u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(&ihdr);
        // CRC32 for IHDR (IEEE 802.3)
        let mut crc: u32 = 0xffff_ffff;
        for &b in &ihdr {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        png.extend_from_slice(&(!crc).to_be_bytes());

        let err = decode_theme_image(&png, "huge.png").unwrap_err();
        assert!(
            format!("{err:#}").to_ascii_lowercase().contains("limit")
                || format!("{err:#}").contains("decode image huge.png"),
            "unexpected error: {err:#}"
        );
    }

    #[test]
    fn read_zip_entry_capped_enforces_cumulative_decompressed_budget() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("budget.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut z = zip::ZipWriter::new(file);
            let opts =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            z.start_file("a.bin", opts).unwrap();
            z.write_all(&vec![b'a'; 600]).unwrap();
            z.start_file("b.bin", opts).unwrap();
            z.write_all(&vec![b'b'; 600]).unwrap();
            z.finish().unwrap();
        }
        let mut archive = ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
        let mut remaining = 1_000u64;
        let first = read_zip_entry_capped(&mut archive, "a.bin", 2_000, &mut remaining).unwrap();
        assert_eq!(first.len(), 600);
        assert_eq!(remaining, 400);
        let err = read_zip_entry_capped(&mut archive, "b.bin", 2_000, &mut remaining).unwrap_err();
        assert!(
            err.to_string()
                .contains("Expanded ZIP exceeds theme size limits")
        );
    }

    #[test]
    fn imports_single_number_image_and_gif_checkers() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("single.zip");
        let fixture = include_bytes!("../../../tests/fixtures/synthetic-board.zip");
        let mut original = ZipArchive::new(std::io::Cursor::new(fixture)).unwrap();
        let mut writer = zip::ZipWriter::new(File::create(&source).unwrap());
        for index in 0..original.len() {
            let mut entry = original.by_index(index).unwrap();
            let name = entry.name().to_owned();
            if name.ends_with("/theme.xml") {
                let mut xml = String::new();
                entry.read_to_string(&mut xml).unwrap();
                let xml = xml
                    .replace("twoImage", "oneImage")
                    .replace("D?.png", "D1.png")
                    .replace("U?.png", "U1.png")
                    .replace("red?.png", "red.gif");
                writer
                    .start_file(name, SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(xml.as_bytes()).unwrap();
            } else if name.ends_with("/red.png") {
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes).unwrap();
                let image = image::load_from_memory(&bytes).unwrap();
                writer
                    .start_file(
                        name.replace("red.png", "red.gif"),
                        SimpleFileOptions::default(),
                    )
                    .unwrap();
                let mut gif = std::io::Cursor::new(Vec::new());
                image.write_to(&mut gif, image::ImageFormat::Gif).unwrap();
                writer.write_all(gif.get_ref()).unwrap();
            } else {
                writer.raw_copy_file(entry).unwrap();
            }
        }
        writer.finish().unwrap();
        let installed = import_bgblitz_theme(&source, &temp.path().join("installed")).unwrap();
        let gpu = BgBlitzGpuTheme::from_decoded(load_bgblitz_zip(&installed.zip_path).unwrap());
        for orientation in NumberOrientation::ALL {
            assert_eq!(gpu.numbers[&orientation].len(), 1);
        }
    }

    #[test]
    fn discover_bgblitz_themes_keeps_valid_zip_on_corrupt_archive_and_stem_collision() {
        let fixture = include_bytes!("../../../tests/fixtures/synthetic-board.zip");
        let dir = tempfile::tempdir().unwrap();

        // Corrupt ZIP sorts alphabetically before the valid ZIP to ensure early
        // errors do not abort the rest of the directory scan.
        let corrupt = dir.path().join("aaa_corrupt.zip");
        std::fs::write(&corrupt, b"not a valid zip archive").unwrap();
        let valid = dir.path().join("synthetic-board.zip");
        std::fs::write(&valid, fixture).unwrap();

        let discovery = discover_bgblitz_themes(dir.path()).unwrap();
        assert_eq!(discovery.entries.len(), 1);
        assert_eq!(discovery.entries[0].id, "bgblitz:synthetic-board");
        assert_eq!(discovery.warnings.len(), 1);
        assert_eq!(discovery.warnings[0].filename, "aaa_corrupt.zip");
        assert!(matches!(
            discovery.warnings[0].kind,
            BgBlitzThemeScanWarningKind::InvalidArchive { .. }
        ));

        // Verify case-insensitive stem collision skips only the colliding entry
        // without aborting discovery of other valid ZIPs (works on both
        // case-sensitive and case-insensitive filesystems such as macOS APFS).
        let dir_upper = tempfile::tempdir().unwrap();
        let dir_lower = tempfile::tempdir().unwrap();
        let first = dir_upper.path().join("Alpha.zip");
        let colliding = dir_lower.path().join("alpha.zip");
        let other = dir_upper.path().join("beta.zip");
        std::fs::write(&first, fixture).unwrap();
        std::fs::write(&colliding, fixture).unwrap();
        std::fs::write(&other, fixture).unwrap();

        let collision_result = discover_bgblitz_zip_paths(vec![first, colliding, other]);
        let ids: Vec<&str> = collision_result
            .entries
            .iter()
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(ids, vec!["bgblitz:alpha", "bgblitz:beta"]);
        assert_eq!(collision_result.warnings.len(), 1);
        assert_eq!(collision_result.warnings[0].filename, "alpha.zip");
        assert_eq!(
            collision_result.warnings[0].kind,
            BgBlitzThemeScanWarningKind::DuplicateStem {
                existing_filename: "Alpha.zip".to_string(),
            }
        );
    }

    #[test]
    fn loads_all_present_local_bgblitz_zips_with_luminance_and_lru_eviction() {
        let repo_themes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/themes");
        let zips: Vec<PathBuf> = std::fs::read_dir(&repo_themes)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "zip"))
            .collect();
        if zips.is_empty() {
            // Fresh checkout without untracked BGBlitz archives (mirrors CI).
            return;
        }

        let mut cache = ThemeAtlasCache::new(Some(repo_themes), 2);
        let discovered = cache
            .scan_bgblitz_dir()
            .expect("discover local BGBlitz ZIPs");
        assert_eq!(discovered, zips.len());

        let ids: Vec<String> = cache
            .bgblitz_entries()
            .iter()
            .map(|e| e.id.clone())
            .collect();
        for id in &ids {
            let gpu = cache
                .get_or_load_bgblitz(id)
                .unwrap_or_else(|| panic!("theme {id} should load"));
            assert_eq!(gpu.numbers.len(), 4);
            assert!(gpu.cubes.contains_key("64"));
            assert!(!gpu.white_checkers.is_empty());
            assert!(!gpu.black_checkers.is_empty());
            if id == "bgblitz:cl_green" {
                assert_eq!(gpu.metrics.bg_width, 2062.0);
                assert_eq!(gpu.metrics.bg_height, 1477.0);
                assert_eq!(gpu.metrics.numbers_y, [682.0, 764.0]);
            }
        }
        if ids.len() > 2 {
            assert_eq!(cache.resident_bgblitz_count(), 2);
            assert!(cache.pending_drop_count() > 0);
        }
    }

    #[test]
    fn bgblitz_async_flip_drops_background_raw_and_caches_flipped_variant() {
        let mut bg = RgbaImage::new(4, 2);
        bg.put_pixel(0, 0, image::Rgba([0x10, 0x20, 0x30, 0xFF]));
        bg.put_pixel(3, 1, image::Rgba([0xAA, 0xBB, 0xCC, 0xFF]));

        let tiny = RgbaImage::from_pixel(2, 2, image::Rgba([0xFF, 0xFF, 0xFF, 0xFF]));
        let decoded = DecodedBgBlitzTheme {
            id: "bgblitz:test_flip".to_string(),
            name: "Test Flip".to_string(),
            metrics: BgBlitzMetrics {
                bg_width: 4.0,
                bg_height: 2.0,
                columns: [0.0; 15],
                checker_offset_x: 0.0,
                checker_offset_y: 0.0,
                white_checker_size: (2.0, 2.0),
                black_checker_size: (2.0, 2.0),
                white_die_size: (2.0, 2.0),
                black_die_size: (2.0, 2.0),
                dice_left_x: 0.0,
                dice_right_x: 0.0,
                cube_left_x: 0.0,
                cube_right_x: 0.0,
                cube_offset_y: 0.0,
                cube_centered_y: 0.0,
                numbers_x: 0.0,
                numbers_y: [0.0, 0.0],
            },
            background: bg,
            white_checkers: vec![tiny.clone()],
            black_checkers: vec![tiny.clone()],
            white_dice: std::array::from_fn(|_| tiny.clone()),
            black_dice: std::array::from_fn(|_| tiny.clone()),
            cubes: HashMap::new(),
            numbers: HashMap::new(),
        };

        let entry = BgBlitzThemeEntry {
            id: decoded.id.clone(),
            name: decoded.name.clone(),
            zip_path: PathBuf::from("/tmp/test_flip.zip"),
            metrics: decoded.metrics.clone(),
            thumbnail_bg: render_image_from_rgba(tiny.clone()),
            thumbnail_white_checker: render_image_from_rgba(tiny.clone()),
            thumbnail_black_checker: render_image_from_rgba(tiny.clone()),
        };
        let mut cache = ThemeAtlasCache::default();
        cache.set_bgblitz_entries(vec![entry.clone()]);
        cache.insert_bgblitz_decoded(decoded, &entry);

        // `background_raw` is already dropped on GPU upload (no duplicate RGBA buffer).
        let gpu = cache
            .get_bgblitz_cached_mut("bgblitz:test_flip")
            .expect("theme cached");
        assert!(gpu.background_raw.is_none());

        // First non-blocking request for (true, true) returns unflipped fallback + flip job.
        let (fallback, req) =
            cache.lookup_or_request_bgblitz_background("bgblitz:test_flip", true, true);
        assert!(fallback.is_some());
        let req = req.expect("should claim background flip job");

        // Duplicate request while in flight must not spawn a second job.
        let (_, dup_req) =
            cache.lookup_or_request_bgblitz_background("bgblitz:test_flip", true, true);
        assert!(dup_req.is_none());

        // Simulate background executor performing the flip.
        let flipped = flip_render_image(&req.base_bg, req.flip_x, req.flip_y)
            .expect("flip_render_image succeeds");
        let flipped_bytes = flipped.as_bytes(0).expect("flipped bytes");
        // Original (3, 1) pixel RGBA [0xAA, 0xBB, 0xCC, 0xFF] -> BGRA [0xCC, 0xBB, 0xAA, 0xFF]
        // moves to (0, 0) after flip_x + flip_y.
        assert_eq!(&flipped_bytes[0..4], &[0xCC, 0xBB, 0xAA, 0xFF]);

        cache.insert_bgblitz_flipped_background("bgblitz:test_flip", true, true, flipped);

        // Subsequent lookup hits cache directly with no new flip request.
        let (cached, next_req) =
            cache.lookup_or_request_bgblitz_background("bgblitz:test_flip", true, true);
        assert!(cached.is_some());
        assert!(next_req.is_none());
        assert!(
            cache
                .get_bgblitz_cached_mut("bgblitz:test_flip")
                .unwrap()
                .background_raw
                .is_none()
        );
    }
}
