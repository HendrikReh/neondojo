//! Complete GPUI `BoardView` (`canvas()` 8-layer painter + interactive
//! click-to-move, hover move-preview arrows, dice-pair click, cube click, move
//! preview arrows, animation clock, and audio cues) plus `BoardGalleryTile` for
//! Settings → Board.

mod accessibility;

use crate::animation::{ActiveVisual, BoardAnimationState, DieHalf, DieUsage, PlayFrame};
use crate::audio::PlayAudioEngine;
use crate::geometry::{
    ARROW_HEAD_LENGTH, ARROW_HEAD_WING, ArrowGeometry, BUILTIN_CHECKER_BODY_FRAC,
    BUILTIN_CUBE_BODY_FRAC, BUILTIN_DIE_BODY_FRAC, BoardGeometry, BoardHitboxes, BoardTransform,
    BoardViewMode, CheckerMotion, DiePlacement, LogicalPoint, LogicalRect, MovePreview,
    MovePreviewStep, NATIVE_FIELD, NATIVE_HEIGHT, NATIVE_OFF_TRAY, NATIVE_POINT_PITCH,
    NATIVE_WIDTH, NumberOrientation, POINT_COLUMNS, PlayOrientation, board_flips, borne_off_counts,
    checker_center, checker_face_rect, cube_rect, decode_match_context, dice_placements,
    move_arrow_geometry, move_preview_steps_from_pairs, number_image_rect, pip_counts,
    point_stack_geometry, relative_point, tray_counts_for_frame, underlay_board,
};
use crate::themes::{
    BgBlitzThemeEntry, BoardThemeConfig, BuiltInGalleryAssets, BuiltInThemeId,
    MovePreviewArrowColor, ThemeAtlasCache, claim_builtin_gallery_decode,
    decode_builtin_gallery_assets, flip_render_image, parsed_builtin_surface_tree,
    quantize_surface_dim, rasterize_surface_tree, try_builtin_gallery_assets,
    warm_builtin_surface_trees,
};
use gpui_kit::{
    App, BorderStyle, BorrowAppContext, Bounds, BoxShadow, Context, Corners, ElementId,
    EventEmitter, Font, FontFeatures, FontWeight, Global, Hsla, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Path, PathBuilder,
    Pixels, Point, Render, RenderImage, ShapedLine, SharedString, StatefulInteractiveElement,
    Styled, TestSupportExt, TextAlign, TextRun, Window, canvas, div, fill, img, linear_color_stop,
    linear_gradient, point, px, quad, rgb, rgba, size,
};
use neondojo_rules::backgammon::initial_board;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Monotonic generation bumped whenever the shared `ThemeAtlasCache` receives
/// newly discovered BGBlitz theme entries. `BoardView::render` reads this
/// global so `gpui-fast`'s `EntityAccessLog` automatically invalidates every
/// live `BoardView` across all workspaces and dialogs.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BoardAtlasGeneration(pub u64);

impl Global for BoardAtlasGeneration {}

impl BoardAtlasGeneration {
    /// Increments the global atlas generation (or initializes it to `1`),
    /// invalidating any `BoardView` that read it during render.
    pub fn bump(cx: &mut App) {
        if cx.has_global::<Self>() {
            cx.update_global::<Self, _>(|state, _| {
                state.0 = state.0.wrapping_add(1);
            });
        } else {
            cx.set_global(Self(1));
        }
    }
}

static SURFACE_TREES_WARM_STARTED: AtomicBool = AtomicBool::new(false);

/// Board position snapshot rendered by `BoardView`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardPosition {
    pub board: [i32; 26],
    /// Player on roll / active perspective (`0` White, `1` Black).
    pub player: u8,
    pub dice: Vec<u8>,
    pub gnubg_match_id: String,
    pub notation: String,
}

impl Default for BoardPosition {
    fn default() -> Self {
        Self {
            board: initial_board(),
            player: 0,
            dice: Vec::new(),
            gnubg_match_id: "MAAAAAAAAAAA".to_string(),
            notation: String::new(),
        }
    }
}

/// Interactive dice state attached to `BoardInteractionState`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoardDiceInteraction {
    pub can_swap: bool,
    pub can_confirm: bool,
    pub can_roll: bool,
    pub can_pass: bool,
    pub used: [DieUsage; 2],
    /// Previous bot roll left faded on the bot's half before human rolls.
    pub previous_roll: Option<(u8, [u8; 2])>,
    /// Opening roll values `[white_die, black_die]` (each `None` while unrolled).
    pub opening: Option<[Option<u8>; 2]>,
    pub rolling: bool,
}

impl BoardDiceInteraction {
    pub fn has_pair_action(&self) -> bool {
        self.opening.is_none()
            && (self.can_roll || self.can_pass || self.can_confirm || self.can_swap)
    }
}

/// Interactive targets for live Play and Study `CheckerPracticeBoard`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoardInteractionState {
    /// Enabled absolute source points and their immediate destinations under the current die order.
    pub checker_moves: BTreeMap<i32, i32>,
    /// Full chained preview steps `(from, to)` for each movable source under the current die order
    /// (showing e.g. both dice combined as two separate arrows, or up to 4 steps for doubles).
    /// When absent for a source in `checker_moves`, falls back to the single immediate step.
    pub checker_move_chains: BTreeMap<i32, Vec<(i32, i32)>>,
    /// Actual dice along the chain, including oversize bear-offs.
    pub checker_dice: BTreeMap<i32, Vec<u8>>,
    pub highlight_sources: bool,
    pub label_steps: bool,
    pub hovered_source: Option<i32>,
    pub dice: Option<BoardDiceInteraction>,
    pub can_double: bool,
    pub cube_interactive: bool,
}

/// Events emitted by `BoardView` on user pointer interaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardEvent {
    PointClicked(i32),
    SourceHovered(Option<i32>),
    DiceClicked,
    CubeClicked,
    RightClicked,
}

/// Emitted by [`BoardView`] when the drawn board's insets inside its canvas or
/// the checker artwork change, so neighbouring panels can follow the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardLayoutChanged;

/// Localized player-bar labels rendered by [`BoardView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardLabels {
    pub locale: neondojo_i18n::Locale,
    pub pips: SharedString,
    pub off: SharedString,
    pub crawford: SharedString,
}

impl Default for BoardLabels {
    fn default() -> Self {
        Self {
            locale: neondojo_i18n::Locale::En,
            pips: "pips".into(),
            off: "off".into(),
            crawford: "Crawford".into(),
        }
    }
}

/// Cumulative paint-cache counters exposed for performance regression tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoardPaintCacheStats {
    pub shape_line_calls: u64,
    pub triangle_builds: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PointTrianglesKey {
    origin_x_bits: u32,
    origin_y_bits: u32,
    scale_bits: u32,
    flip_x_neg: bool,
    flip_y_neg: bool,
}

struct CachedPointTriangles {
    key: PointTrianglesKey,
    top: [Option<Path>; 12],
    bottom: [Option<Path>; 12],
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ShapedTextKey {
    text: String,
    font_size_bits: u32,
    weight_bits: u32,
    color_bits: [u32; 4],
}

#[derive(Default)]
struct BoardPaintCache {
    point_triangles: Option<CachedPointTriangles>,
    shaped_lines: HashMap<ShapedTextKey, Arc<ShapedLine>>,
    stats: BoardPaintCacheStats,
}

impl BoardPaintCache {
    fn point_triangles(&mut self, transform: &BoardTransform) -> &CachedPointTriangles {
        let board_origin = transform.board_bounds().origin;
        let key = PointTrianglesKey {
            origin_x_bits: f32::from(board_origin.x).to_bits(),
            origin_y_bits: f32::from(board_origin.y).to_bits(),
            scale_bits: transform.scale.to_bits(),
            flip_x_neg: transform.flip_x < 0.0,
            flip_y_neg: transform.flip_y < 0.0,
        };
        let needs_rebuild = self
            .point_triangles
            .as_ref()
            .is_none_or(|cached| cached.key != key);
        if needs_rebuild {
            let mut builds = 0u64;
            let top = std::array::from_fn(|i| {
                let center = BoardGeometry::native_point_x(i);
                let left = center - NATIVE_POINT_PITCH / 2.0;
                let right = center + NATIVE_POINT_PITCH / 2.0;
                builds += 1;
                build_triangle_path(
                    transform.map_point(LogicalPoint::new(left, NATIVE_FIELD.y)),
                    transform.map_point(LogicalPoint::new(right, NATIVE_FIELD.y)),
                    transform.map_point(LogicalPoint::new(center, 214.0)),
                )
            });
            let bottom = std::array::from_fn(|i| {
                let center = BoardGeometry::native_point_x(i);
                let left = center - NATIVE_POINT_PITCH / 2.0;
                let right = center + NATIVE_POINT_PITCH / 2.0;
                builds += 1;
                build_triangle_path(
                    transform.map_point(LogicalPoint::new(left, NATIVE_FIELD.bottom())),
                    transform.map_point(LogicalPoint::new(right, NATIVE_FIELD.bottom())),
                    transform.map_point(LogicalPoint::new(center, 256.0)),
                )
            });
            self.stats.triangle_builds += builds;
            self.point_triangles = Some(CachedPointTriangles { key, top, bottom });
        }
        self.point_triangles.as_ref().unwrap()
    }

    fn shaped_line(
        &mut self,
        window: &Window,
        text: &str,
        font_size: Pixels,
        weight: FontWeight,
        color: Hsla,
    ) -> Arc<ShapedLine> {
        let key = ShapedTextKey {
            text: text.to_string(),
            font_size_bits: f32::from(font_size).to_bits(),
            weight_bits: weight.0.to_bits(),
            color_bits: [
                color.h.to_bits(),
                color.s.to_bits(),
                color.l.to_bits(),
                color.a.to_bits(),
            ],
        };
        if let Some(existing) = self.shaped_lines.get(&key) {
            return Arc::clone(existing);
        }
        if self.shaped_lines.len() >= 128 {
            self.shaped_lines.clear();
        }
        let shared: SharedString = text.to_string().into();
        let font = Font {
            weight,
            ..Default::default()
        };
        let run = TextRun {
            len: shared.len(),
            font,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = Arc::new(
            window
                .text_system()
                .shape_line(shared, font_size, &[run], None),
        );
        self.stats.shape_line_calls += 1;
        self.shaped_lines.insert(key, Arc::clone(&shaped));
        shaped
    }
}

/// Interactive GPU-accelerated Backgammon Board view supporting the built-in
/// themes, 13 BGBlitz ZIP themes, mixed piece artwork, 4 orientations, move
/// preview arrows, live animations, hit-testing, and game audio.
pub struct BoardView {
    id: ElementId,
    position: BoardPosition,
    white_name: String,
    black_name: String,
    labels: BoardLabels,
    accessible_description: Option<SharedString>,
    theme_config: BoardThemeConfig,
    play_orientation: Option<PlayOrientation>,
    /// Optional override for point-number perspective (e.g. active player on roll
    /// during fixed-board Human vs Human play). Falls back to `play_orientation.human`
    /// or `position.player` when `None`.
    play_number_player: Option<u8>,
    preview: Option<MovePreview>,
    /// Static demo move-preview steps rendered using the interactive hover arrow color
    /// and opacity (used by Settings → Board to live-preview arrow styling).
    hover_preview_demo: Option<Vec<MovePreviewStep>>,
    view_mode: BoardViewMode,
    highlight_changes: bool,
    cube_offer_pending: bool,
    show_pip_counts: bool,
    show_player_bars: bool,
    min_canvas_height: f32,
    show_move_chooser: bool,
    show_both_dice_colors: bool,
    review_outline: Option<Hsla>,
    review_points: Option<([bool; 26], Hsla)>,
    interaction: Option<BoardInteractionState>,
    animation: BoardAnimationState,
    /// When `true`, an external coordinator (such as `PlayAnimationEntity`) owns
    /// the authoritative animation clock and pushes sampled visuals via
    /// [`Self::set_external_visual`], so `BoardView::render` does not run a
    /// duplicate `BoardAnimationState` or `window.request_animation_frame()` loop.
    external_animation_clock: bool,
    external_visual: Option<ActiveVisual>,
    external_pending_roll_faces: Option<[u8; 2]>,
    audio: Option<PlayAudioEngine>,
    atlas: Arc<Mutex<ThemeAtlasCache>>,
    last_hitboxes: Arc<Mutex<BoardHitboxes>>,
    last_surface_bucket: Arc<AtomicU64>,
    paint_cache: Arc<Mutex<BoardPaintCache>>,
    /// Space between the canvas and the drawn board, `[top, bottom]`.
    fit_insets: Arc<Mutex<[f32; 2]>>,
    /// Checker artwork of the active theme, `[white, black]`.
    checker_sprites: [Option<Arc<RenderImage>>; 2],
    hover_dice: bool,
    hover_cube: bool,
    pressed_dice: bool,
    pressed_cube: bool,
}

impl EventEmitter<BoardEvent> for BoardView {}
impl EventEmitter<BoardLayoutChanged> for BoardView {}

impl BoardView {
    /// Default minimum canvas height, excluding the optional player bars.
    pub const MIN_CANVAS_HEIGHT: f32 = 160.0;

    pub fn new(id: impl Into<ElementId>, atlas: Arc<Mutex<ThemeAtlasCache>>) -> Self {
        Self {
            id: id.into(),
            position: BoardPosition::default(),
            white_name: "White".to_string(),
            black_name: "Black".to_string(),
            labels: BoardLabels::default(),
            accessible_description: None,
            theme_config: BoardThemeConfig::default(),
            play_orientation: None,
            play_number_player: None,
            preview: None,
            hover_preview_demo: None,
            view_mode: BoardViewMode::Before,
            highlight_changes: false,
            cube_offer_pending: false,
            show_pip_counts: true,
            show_player_bars: true,
            min_canvas_height: Self::MIN_CANVAS_HEIGHT,
            show_move_chooser: true,
            show_both_dice_colors: false,
            review_outline: None,
            review_points: None,
            interaction: None,
            animation: BoardAnimationState::default(),
            external_animation_clock: false,
            external_visual: None,
            external_pending_roll_faces: None,
            audio: None,
            atlas,
            last_hitboxes: Arc::new(Mutex::new(BoardHitboxes::default())),
            last_surface_bucket: Arc::new(AtomicU64::new(0)),
            paint_cache: Arc::new(Mutex::new(BoardPaintCache::default())),
            fit_insets: Arc::new(Mutex::new([0.0, 0.0])),
            checker_sprites: [None, None],
            hover_dice: false,
            hover_cube: false,
            pressed_dice: false,
            pressed_cube: false,
        }
    }

    pub fn set_position(&mut self, position: BoardPosition, cx: &mut Context<Self>) {
        if self.position == position {
            return;
        }
        self.position = position;
        self.accessible_description = None;
        cx.notify();
    }

    pub fn set_players(
        &mut self,
        white: impl Into<String>,
        black: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let white = white.into();
        let black = black.into();
        if self.white_name == white && self.black_name == black {
            return;
        }
        self.white_name = white;
        self.black_name = black;
        cx.notify();
    }

    pub fn set_labels(&mut self, labels: BoardLabels, cx: &mut Context<Self>) {
        if self.labels == labels {
            return;
        }
        self.labels = labels;
        self.accessible_description = None;
        cx.notify();
    }

    /// Artwork the board currently draws with.
    pub fn theme_config(&self) -> &BoardThemeConfig {
        &self.theme_config
    }

    pub fn set_theme_config(&mut self, config: BoardThemeConfig, cx: &mut Context<Self>) {
        if self.theme_config == config {
            return;
        }
        self.theme_config = config;
        cx.notify();
    }

    pub fn set_play_orientation(
        &mut self,
        orientation: Option<PlayOrientation>,
        cx: &mut Context<Self>,
    ) {
        if self.play_orientation == orientation {
            return;
        }
        self.play_orientation = orientation;
        self.accessible_description = None;
        cx.notify();
    }

    /// Overrides which player's perspective (`0` = White, `1` = Black) drives point
    /// numbering and move-chooser labels without flipping the board layout.
    pub fn set_play_number_player(&mut self, player: Option<u8>, cx: &mut Context<Self>) {
        if self.play_number_player == player {
            return;
        }
        self.play_number_player = player;
        self.accessible_description = None;
        cx.notify();
    }

    pub(super) fn effective_number_player(&self) -> u8 {
        self.play_number_player
            .or_else(|| self.play_orientation.map(|o| o.human))
            .unwrap_or(self.position.player)
    }

    /// Outline the destination stacks when studying a completed play.
    pub fn set_highlight_changes(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.highlight_changes != enabled {
            self.highlight_changes = enabled;
            cx.notify();
        }
    }

    pub fn set_preview(
        &mut self,
        preview: Option<MovePreview>,
        mode: BoardViewMode,
        cx: &mut Context<Self>,
    ) {
        if self.preview == preview && self.view_mode == mode {
            return;
        }
        self.preview = preview;
        self.accessible_description = None;
        self.view_mode = mode;
        cx.notify();
    }

    /// Sets static demo move-preview steps rendered with the configured interactive
    /// arrow color and opacity (used by Settings → Board).
    pub fn set_hover_preview_demo(
        &mut self,
        steps: Option<Vec<MovePreviewStep>>,
        cx: &mut Context<Self>,
    ) {
        if self.hover_preview_demo == steps {
            return;
        }
        self.hover_preview_demo = steps;
        cx.notify();
    }

    pub fn position(&self) -> &BoardPosition {
        &self.position
    }

    pub fn interaction(&self) -> Option<&BoardInteractionState> {
        self.interaction.as_ref()
    }

    /// The move shown on the board and how it is shown.
    pub fn preview(&self) -> (Option<&MovePreview>, BoardViewMode) {
        (self.preview.as_ref(), self.view_mode)
    }

    pub fn cube_offer_pending(&self) -> bool {
        self.cube_offer_pending
    }

    pub fn set_cube_offer_pending(&mut self, pending: bool, cx: &mut Context<Self>) {
        if self.cube_offer_pending == pending {
            return;
        }
        self.cube_offer_pending = pending;
        self.accessible_description = None;
        cx.notify();
    }

    pub fn set_show_pip_counts(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_pip_counts == show {
            return;
        }
        self.show_pip_counts = show;
        cx.notify();
    }

    /// Lets a thumbnail shrink the board below [`Self::MIN_CANVAS_HEIGHT`], so
    /// that its frame shows the whole board.
    pub fn allow_thumbnail_size(&mut self, cx: &mut Context<Self>) {
        self.min_canvas_height = 0.0;
        cx.notify();
    }

    pub fn set_show_player_bars(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_player_bars == show {
            return;
        }
        self.show_player_bars = show;
        cx.notify();
    }

    pub fn show_player_bars(&self) -> bool {
        self.show_player_bars
    }

    /// Hides the checker move chooser below the canvas, for hosts that render
    /// it elsewhere with [`BoardView::move_chooser_for`].
    pub fn set_show_move_chooser(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_move_chooser == show {
            return;
        }
        self.show_move_chooser = show;
        cx.notify();
    }

    /// Space between the canvas edges and the drawn board, `[top, bottom]`,
    /// from the last paint. The board is centered when its width limits it.
    pub fn fit_insets(&self) -> [Pixels; 2] {
        let insets = self.fit_insets.lock().map(|g| *g).unwrap_or([0.0, 0.0]);
        [px(insets[0]), px(insets[1])]
    }

    /// Checker artwork of the active theme, `[white, black]`, once loaded.
    pub fn checker_sprites(&self) -> [Option<Arc<RenderImage>>; 2] {
        self.checker_sprites.clone()
    }

    pub fn set_show_both_dice_colors(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_both_dice_colors == show {
            return;
        }
        self.show_both_dice_colors = show;
        cx.notify();
    }

    /// Mark absolute points (including both bars) without changing play input or hit testing.
    pub fn set_review_points(
        &mut self,
        points: Option<([bool; 26], Hsla)>,
        cx: &mut Context<Self>,
    ) {
        if self.review_points != points {
            self.review_points = points;
            cx.notify();
        }
    }

    pub fn set_review_outline(&mut self, color: Option<Hsla>, cx: &mut Context<Self>) {
        if self.review_outline == color {
            return;
        }
        self.review_outline = color;
        cx.notify();
    }

    pub fn set_interaction(
        &mut self,
        interaction: Option<BoardInteractionState>,
        cx: &mut Context<Self>,
    ) {
        if self.interaction == interaction {
            return;
        }
        let opening = |i: &BoardInteractionState| i.dice.as_ref().and_then(|d| d.opening);
        if self.interaction.as_ref().and_then(opening) != interaction.as_ref().and_then(opening) {
            self.accessible_description = None;
        }
        self.interaction = interaction;
        cx.notify();
    }

    pub fn set_audio(&mut self, audio: Option<PlayAudioEngine>) {
        self.audio = audio;
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.animation.set_reduced_motion(reduced);
    }

    /// Delegates animation stepping to an external authoritative clock (e.g.
    /// `PlayAnimationEntity`), disabling `BoardView`'s internal `request_animation_frame` loop.
    pub fn set_external_animation_clock(&mut self, enabled: bool) {
        self.external_animation_clock = enabled;
        if enabled {
            self.animation.cancel();
        } else {
            self.external_visual = None;
            self.external_pending_roll_faces = None;
        }
    }

    /// Pushes a sampled visual frame from an external animation clock directly
    /// into this `BoardView`, notifying only this view for repaint.
    pub fn set_external_visual(
        &mut self,
        visual: Option<ActiveVisual>,
        pending_roll_faces: Option<[u8; 2]>,
        cx: &mut Context<Self>,
    ) {
        self.external_visual = visual;
        self.external_pending_roll_faces = pending_roll_faces;
        cx.notify();
    }

    pub fn enqueue_animation(
        &mut self,
        frames: impl IntoIterator<Item = PlayFrame>,
        cx: &mut Context<Self>,
    ) {
        if self.external_animation_clock {
            return;
        }
        self.animation.enqueue(frames, Instant::now());
        cx.notify();
    }

    pub fn cancel_animation(&mut self, cx: &mut Context<Self>) {
        self.animation.cancel();
        self.external_visual = None;
        self.external_pending_roll_faces = None;
        if let Some(audio) = &self.audio {
            audio.stop();
        }
        cx.notify();
    }

    pub fn is_animating(&self) -> bool {
        if self.external_animation_clock {
            self.external_visual.is_some() || self.external_pending_roll_faces.is_some()
        } else {
            self.animation.is_active()
        }
    }

    /// Returns a snapshot of the most recently painted screen-space hitboxes
    /// (also used in headless `#[gpui_kit::test]` verification).
    pub fn last_hitboxes(&self) -> BoardHitboxes {
        self.last_hitboxes
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Returns cumulative paint-cache counters (`shape_line_calls`, `triangle_builds`).
    pub fn paint_cache_stats(&self) -> BoardPaintCacheStats {
        self.paint_cache
            .lock()
            .map(|guard| guard.stats)
            .unwrap_or_default()
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hitboxes = self.last_hitboxes();
        let pos = event.position;
        let next_dice = self
            .interaction
            .as_ref()
            .and_then(|i| i.dice.as_ref())
            .is_some_and(BoardDiceInteraction::has_pair_action)
            && hitboxes.hit_test_dice(pos);
        let next_cube = self
            .interaction
            .as_ref()
            .is_some_and(|i| i.cube_interactive && i.can_double)
            && hitboxes.hit_test_cube(pos);

        let mut changed = false;
        if self.hover_dice != next_dice {
            self.hover_dice = next_dice;
            changed = true;
        }
        if self.hover_cube != next_cube {
            self.hover_cube = next_cube;
            changed = true;
        }

        if let Some(inter) = self.interaction.as_mut() {
            let hovered = hitboxes.hit_test_source_hover(pos);
            if inter.hovered_source != hovered {
                inter.hovered_source = hovered;
                cx.emit(BoardEvent::SourceHovered(hovered));
                changed = true;
            }
        }

        if changed {
            cx.notify();
        }
    }

    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        let hitboxes = self.last_hitboxes();
        let pos = event.position;

        if let Some(inter) = &self.interaction {
            if inter.cube_interactive && inter.can_double && hitboxes.hit_test_cube(pos) {
                self.pressed_cube = true;
                cx.emit(BoardEvent::CubeClicked);
                cx.notify();
                return;
            }
            if inter
                .dice
                .as_ref()
                .is_some_and(BoardDiceInteraction::has_pair_action)
                && hitboxes.hit_test_dice(pos)
            {
                self.pressed_dice = true;
                cx.emit(BoardEvent::DiceClicked);
                cx.notify();
                return;
            }
            if let Some(pt) = hitboxes.hit_test_point(pos)
                && inter.checker_moves.contains_key(&pt)
            {
                cx.emit(BoardEvent::PointClicked(pt));
                cx.notify();
            }
        }
    }

    fn handle_right_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Right {
            return;
        }
        if self.interaction.is_some() && self.last_hitboxes().board_bounds.contains(&event.position)
        {
            cx.emit(BoardEvent::RightClicked);
            cx.stop_propagation();
        }
    }

    fn handle_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pressed_dice || self.pressed_cube {
            self.pressed_dice = false;
            self.pressed_cube = false;
            cx.notify();
        }
    }
}

type SizedSprite = (Arc<RenderImage>, (f32, f32));
type DiceSpritePair = (Arc<RenderImage>, Arc<RenderImage>);

#[derive(Clone, Default)]
struct FrameThemeTextures {
    bgblitz_background: Option<Arc<RenderImage>>,
    bgblitz_numbers: Option<Arc<[SizedSprite]>>,
    bgblitz_white_checkers: Option<Vec<SizedSprite>>,
    bgblitz_black_checkers: Option<Vec<SizedSprite>>,
    bgblitz_cube_face: Option<Arc<RenderImage>>,
    bgblitz_cube_dims: Option<(f32, f32)>,
    bgblitz_white_dice: Option<[DiceSpritePair; 6]>,
    bgblitz_black_dice: Option<[DiceSpritePair; 6]>,
    builtin_board: Option<Arc<RenderImage>>,
    builtin_white_checkers: Option<[Arc<RenderImage>; 6]>,
    builtin_black_checkers: Option<[Arc<RenderImage>; 6]>,
    builtin_cube: Option<Arc<RenderImage>>,
    builtin_white_dice: Option<[DiceSpritePair; 6]>,
    builtin_black_dice: Option<[DiceSpritePair; 6]>,
    builtin_surface: Option<Arc<RenderImage>>,
}

struct PaintSnapshot {
    before_play: Option<[i32; 26]>,
    geom: BoardGeometry,
    board_theme_builtin: BuiltInThemeId,
    checker_theme_id: String,
    cube_theme_id: String,
    dice_theme_id: String,
    flip_x: f32,
    flip_y: f32,
    number_player: u8,
    number_orientation: NumberOrientation,
    static_board: [i32; 26],
    tray_counts: [i32; 2],
    cube_value: i32,
    cube_owner: Option<u8>,
    dice_entries: Vec<(u8, Option<u8>)>,
    dice_split: bool,
    side_by_owner: bool,
    dice_usage: [DieUsage; 2],
    dice_tumble_offset: (f32, f32),
    dice_opacity: f32,
    dice_hover: bool,
    dice_pressed: bool,
    cube_hover: bool,
    cube_pressed: bool,
    review_points: Option<([bool; 26], Hsla)>,
    source_points: Vec<i32>,
    highlight_sources: bool,
    label_steps: bool,
    motions: Vec<CheckerMotion>,
    motion_before: [i32; 26],
    motion_after: [i32; 26],
    motion_progress: f32,
    motion_opacity: f32,
    arrows: Vec<ArrowGeometry>,
    hover_arrows: Vec<ArrowGeometry>,
    hover_arrow_color: MovePreviewArrowColor,
    hover_arrow_opacity: f32,
    textures: FrameThemeTextures,
    last_hitboxes: Arc<Mutex<BoardHitboxes>>,
    last_surface_bucket: Arc<AtomicU64>,
    paint_cache: Arc<Mutex<BoardPaintCache>>,
}

fn pack_surface_bucket(w: u32, h: u32) -> u64 {
    ((w as u64) << 32) | (h as u64)
}

fn unpack_surface_bucket(packed: u64) -> (u32, u32) {
    ((packed >> 32) as u32, packed as u32)
}

impl Render for BoardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (active_visual, pending_roll_faces) = if self.external_animation_clock {
            (
                self.external_visual.clone(),
                self.external_pending_roll_faces,
            )
        } else {
            let now = Instant::now();
            let tick = self.animation.sample(now);
            if !tick.sounds.is_empty()
                && let Some(audio) = &self.audio
            {
                audio.play(&tick.sounds);
            }
            if tick.needs_next_frame {
                window.request_animation_frame();
            }
            let pending = if tick.visual.is_none() {
                self.animation.pending_roll_faces(now)
            } else {
                None
            };
            (tick.visual, pending)
        };

        let effective_mode = if self.preview.as_ref().is_some_and(MovePreview::is_ok) {
            self.view_mode
        } else {
            BoardViewMode::Before
        };

        // Resolve displayed position (Before / Arrows / After).
        let (displayed_board, displayed_dice) = match (effective_mode, &self.preview) {
            (BoardViewMode::After, Some(MovePreview::Ok { board, .. })) => (*board, Vec::new()),
            _ => (self.position.board, self.position.dice.clone()),
        };

        let (
            static_board,
            tray_counts,
            motions,
            motion_before,
            motion_after,
            motion_progress,
            motion_opacity,
            anim_dice,
            anim_player,
            anim_opening,
            dice_tumble_offset,
            dice_opacity,
        ) = match &active_visual {
            Some(ActiveVisual::Checker {
                before,
                after,
                player,
                dice,
                motions,
                progress,
                opacity,
            }) => (
                underlay_board(before, motions),
                tray_counts_for_frame(before, motions),
                motions.clone(),
                *before,
                *after,
                *progress,
                *opacity,
                Some(dice.clone()),
                Some(*player),
                false,
                (0.0, 0.0),
                1.0,
            ),
            Some(ActiveVisual::Dice {
                before,
                player,
                dice,
                opening,
                tumble_offset,
                opacity,
                ..
            }) => (
                *before,
                borne_off_counts(before),
                Vec::new(),
                *before,
                *before,
                1.0,
                1.0,
                Some(dice.clone()),
                Some(*player),
                *opening,
                *tumble_offset,
                *opacity,
            ),
            None => (
                displayed_board,
                borne_off_counts(&displayed_board),
                Vec::new(),
                displayed_board,
                displayed_board,
                1.0,
                1.0,
                pending_roll_faces.map(|f| f.to_vec()),
                None,
                false,
                (0.0, 0.0),
                1.0,
            ),
        };

        let number_player = self.effective_number_player();
        let (flip_x, flip_y) = self
            .play_orientation
            .map_or((1.0, 1.0), |o| board_flips(o.human, o.direction));
        let number_orientation = NumberOrientation::from_orientation(flip_x, number_player);

        let context = decode_match_context(&self.position.gnubg_match_id);
        let cube_pending = context.doubled || self.cube_offer_pending;
        let cube_value = context.cube * if cube_pending { 2 } else { 1 };
        let cube_owner = if cube_pending { None } else { context.owner };

        if self.accessible_description.is_none() && window.is_a11y_enabled() {
            self.accessible_description = Some(
                self.board_description(
                    &displayed_board,
                    &displayed_dice,
                    number_player,
                    &context,
                    cube_value,
                    cube_pending,
                )
                .into(),
            );
        }
        let dice_inter = self.interaction.as_ref().and_then(|i| i.dice.as_ref());
        let opening = if anim_opening {
            anim_dice
                .as_ref()
                .map(|d| [d.first().copied(), d.get(1).copied()])
        } else {
            dice_inter.and_then(|d| d.opening)
        };
        let dice_split = opening.is_some() || self.show_both_dice_colors;
        let (visible_dice, dice_owner) = if let Some(d) = &anim_dice {
            (d.clone(), anim_player.unwrap_or(self.position.player))
        } else if let Some((prev_player, prev_dice)) = dice_inter.and_then(|d| d.previous_roll) {
            (prev_dice.to_vec(), prev_player)
        } else {
            (displayed_dice, self.position.player)
        };

        let dice_entries: Vec<(u8, Option<u8>)> = if let Some(op) = opening {
            vec![(0, op[0]), (1, op[1])]
        } else {
            visible_dice
                .iter()
                .copied()
                .filter(|&v| (1..=6).contains(&v))
                .enumerate()
                .map(|(i, v)| {
                    (
                        if self.show_both_dice_colors {
                            (i % 2) as u8
                        } else {
                            dice_owner
                        },
                        Some(v),
                    )
                })
                .collect()
        };

        let dice_usage = if active_visual.is_some() {
            [DieUsage::Unused, DieUsage::Unused]
        } else if dice_inter.and_then(|d| d.previous_roll).is_some() {
            [DieUsage::Used, DieUsage::Used]
        } else {
            dice_inter.map_or([DieUsage::Unused, DieUsage::Unused], |d| d.used)
        };

        // Register with gpui-fast's global access log so async BGBlitz theme
        // discovery invalidates every mounted BoardView automatically.
        let _atlas_generation = cx.try_global::<BoardAtlasGeneration>().map(|g| g.0);
        if !SURFACE_TREES_WARM_STARTED.swap(true, Ordering::AcqRel) {
            cx.background_executor()
                .spawn(async {
                    warm_builtin_surface_trees();
                })
                .detach();
        }

        let board_theme_builtin =
            BuiltInThemeId::parse(&self.theme_config.board_theme).unwrap_or(BuiltInThemeId::Forest);
        let checker_theme_id = self.theme_config.resolved_checker_id().to_string();
        let cube_theme_id = self.theme_config.resolved_cube_id().to_string();
        let dice_theme_id = self.theme_config.resolved_dice_id().to_string();

        // Single per-frame atlas lock: flush evictions, snapshot all GPU textures
        // needed for bars, prepaint, and paint_board, and collect any off-thread
        // BGBlitz ZIP / flip / surface raster requests without blocking the UI thread.
        let (
            geom,
            textures,
            white_bar_sprite,
            black_bar_sprite,
            bgblitz_loads,
            bgblitz_flip_load,
            surface_load,
        ) = {
            let mut atlas = self.atlas.lock().expect("atlas lock");
            atlas.flush_evictions(Some(window), cx);

            let mut bgblitz_loads = Vec::new();
            for id in [
                self.theme_config.board_theme.as_str(),
                checker_theme_id.as_str(),
                cube_theme_id.as_str(),
                dice_theme_id.as_str(),
            ] {
                if let Some(entry) = atlas.take_bgblitz_load_request(id) {
                    bgblitz_loads.push(entry);
                }
            }

            let mut textures = FrameThemeTextures::default();
            let mut bgblitz_flip_load = None;
            let geom = if let Some(bg_board) =
                atlas.get_bgblitz_cached_mut(&self.theme_config.board_theme)
            {
                let metrics = bg_board.metrics.clone();
                textures.bgblitz_numbers = bg_board.numbers.get(&number_orientation).cloned();
                let (bg_img, flip_req) = atlas.lookup_or_request_bgblitz_background(
                    &self.theme_config.board_theme,
                    flip_x < 0.0,
                    flip_y < 0.0,
                );
                textures.bgblitz_background = bg_img;
                bgblitz_flip_load = flip_req;
                BoardGeometry::BgBlitz(metrics)
            } else {
                textures.builtin_board =
                    atlas.builtin_board(board_theme_builtin, flip_x < 0.0, flip_y < 0.0);
                BoardGeometry::BuiltIn
            };

            if let Some(bg_checkers) = atlas.get_bgblitz_cached_mut(&checker_theme_id) {
                textures.bgblitz_white_checkers = Some(
                    bg_checkers
                        .white_checkers
                        .iter()
                        .map(|(img, dims)| (Arc::clone(img), *dims))
                        .collect(),
                );
                textures.bgblitz_black_checkers = Some(
                    bg_checkers
                        .black_checkers
                        .iter()
                        .map(|(img, dims)| (Arc::clone(img), *dims))
                        .collect(),
                );
            } else if let Some(builtin) = BuiltInThemeId::parse(&checker_theme_id) {
                textures.builtin_white_checkers = atlas
                    .builtin_checkers(builtin, true)
                    .map(|set| std::array::from_fn(|i| Arc::clone(&set[i])));
                textures.builtin_black_checkers = atlas
                    .builtin_checkers(builtin, false)
                    .map(|set| std::array::from_fn(|i| Arc::clone(&set[i])));
            }

            if let Some(bg_cube) = atlas.get_bgblitz_cached_mut(&cube_theme_id) {
                if let Some((img, dims)) = bg_cube.cube_sprite(cube_value, cube_owner, cube_pending)
                {
                    textures.bgblitz_cube_face = Some(Arc::clone(img));
                    textures.bgblitz_cube_dims = Some(*dims);
                }
            } else {
                let cube_builtin =
                    BuiltInThemeId::parse(&cube_theme_id).unwrap_or(BuiltInThemeId::Forest);
                textures.builtin_cube = atlas.builtin_cube_face(cube_builtin, cube_value);
            }

            if let Some(bg_dice) = atlas.get_bgblitz_cached_mut(&dice_theme_id) {
                textures.bgblitz_white_dice = Some(std::array::from_fn(|i| {
                    (
                        Arc::clone(&bg_dice.white_dice[i].0),
                        Arc::clone(&bg_dice.white_dice[i].1),
                    )
                }));
                textures.bgblitz_black_dice = Some(std::array::from_fn(|i| {
                    (
                        Arc::clone(&bg_dice.black_dice[i].0),
                        Arc::clone(&bg_dice.black_dice[i].1),
                    )
                }));
            } else {
                let die_builtin =
                    BuiltInThemeId::parse(&dice_theme_id).unwrap_or(BuiltInThemeId::Forest);
                textures.builtin_white_dice = atlas.builtin_dice(die_builtin, true).map(|faces| {
                    std::array::from_fn(|i| (Arc::clone(&faces[i].0), Arc::clone(&faces[i].1)))
                });
                textures.builtin_black_dice = atlas.builtin_dice(die_builtin, false).map(|faces| {
                    std::array::from_fn(|i| (Arc::clone(&faces[i].0), Arc::clone(&faces[i].1)))
                });
            }

            let mut surface_load = None;
            if matches!(geom, BoardGeometry::BuiltIn) && board_theme_builtin.surface_svg().is_some()
            {
                let (bw, bh) =
                    unpack_surface_bucket(self.last_surface_bucket.load(Ordering::Acquire));
                let (req_w, req_h) = if bw > 0 && bh > 0 {
                    (bw, bh)
                } else {
                    (640, 512)
                };
                let (cached, request) =
                    atlas.lookup_or_request_builtin_surface(board_theme_builtin, req_w, req_h);
                textures.builtin_surface = cached;
                surface_load = request;
            }

            let white_bar_sprite = textures
                .bgblitz_white_checkers
                .as_ref()
                .and_then(|list| list.first().map(|(img, _)| Arc::clone(img)))
                .or_else(|| {
                    textures
                        .builtin_white_checkers
                        .as_ref()
                        .map(|pair| Arc::clone(&pair[0]))
                });
            let black_bar_sprite = textures
                .bgblitz_black_checkers
                .as_ref()
                .and_then(|list| list.first().map(|(img, _)| Arc::clone(img)))
                .or_else(|| {
                    textures
                        .builtin_black_checkers
                        .as_ref()
                        .map(|pair| Arc::clone(&pair[0]))
                });

            (
                geom,
                textures,
                white_bar_sprite,
                black_bar_sprite,
                bgblitz_loads,
                bgblitz_flip_load,
                surface_load,
            )
        };

        // Flip BGBlitz background textures off the UI thread so flipping
        // 2062x1477 RGBA buffers never blocks render or atlas.lock().
        if let Some(req) = bgblitz_flip_load {
            let atlas = Arc::clone(&self.atlas);
            let bg = cx.background_executor().spawn(async move {
                let flipped = flip_render_image(&req.base_bg, req.flip_x, req.flip_y);
                (req.theme_id, req.flip_x, req.flip_y, flipped)
            });
            cx.spawn(async move |this, cx| {
                let (theme_id, flip_x, flip_y, flipped) = bg.await;
                if let Ok(mut guard) = atlas.lock() {
                    if let Some(image) = flipped {
                        guard.insert_bgblitz_flipped_background(&theme_id, flip_x, flip_y, image);
                    } else {
                        guard.mark_bgblitz_flip_failed(&theme_id, flip_x, flip_y);
                    }
                }
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }

        // Decode any requested BGBlitz ZIP themes off the UI thread and commit via
        // `ThemeAtlasCache::insert_bgblitz_decoded`.
        for entry in bgblitz_loads {
            let atlas = Arc::clone(&self.atlas);
            let bg = cx.background_executor().spawn(async move {
                let res = ThemeAtlasCache::decode_bgblitz_background(&entry.zip_path);
                (entry, res)
            });
            cx.spawn(async move |this, cx| {
                let (entry, res) = bg.await;
                if let Ok(mut guard) = atlas.lock() {
                    match res {
                        Ok(decoded) => guard.insert_bgblitz_decoded(decoded, &entry),
                        Err(err) => {
                            tracing::warn!("failed to decode BGBlitz theme {}: {err:#}", entry.id);
                            guard.mark_bgblitz_load_failed(&entry.id);
                        }
                    }
                }
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }

        // Rasterize resized built-in SVG surface buckets off the UI thread.
        if let Some((theme, bucket_w, bucket_h)) = surface_load {
            let atlas = Arc::clone(&self.atlas);
            let bg = cx.background_executor().spawn(async move {
                let rendered = parsed_builtin_surface_tree(theme)
                    .and_then(|tree| rasterize_surface_tree(&tree, bucket_w, bucket_h).ok());
                (theme, bucket_w, bucket_h, rendered)
            });
            cx.spawn(async move |this, cx| {
                let (theme, bucket_w, bucket_h, rendered) = bg.await;
                if let Ok(mut guard) = atlas.lock() {
                    if let Some(image) = rendered {
                        guard.insert_builtin_surface(theme, bucket_w, bucket_h, image);
                    } else {
                        guard.mark_builtin_surface_failed(theme, bucket_w, bucket_h);
                    }
                }
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }

        let arrows = if effective_mode == BoardViewMode::Arrows
            && let Some(MovePreview::Ok { steps, .. }) = &self.preview
        {
            move_arrow_geometry(&self.position.board, self.position.player, steps, &geom)
        } else {
            Vec::new()
        };

        let hover_arrows = if !arrows.is_empty() {
            Vec::new()
        } else if let Some(demo_steps) = &self.hover_preview_demo {
            move_arrow_geometry(
                &self.position.board,
                self.position.player,
                demo_steps,
                &geom,
            )
        } else if let Some(inter) = &self.interaction
            && let Some(src) = inter.hovered_source
        {
            let chain: Vec<(i32, i32)> = inter
                .checker_move_chains
                .get(&src)
                .filter(|c| !c.is_empty())
                .cloned()
                .or_else(|| inter.checker_moves.get(&src).map(|&dest| vec![(src, dest)]))
                .unwrap_or_default();
            if chain.is_empty() {
                Vec::new()
            } else {
                let mut steps = move_preview_steps_from_pairs(
                    &self.position.board,
                    self.position.player,
                    &chain,
                );
                if let Some(dice) = inter.checker_dice.get(&src) {
                    for (step, die) in steps.iter_mut().zip(dice) {
                        step.die = i32::from(*die);
                    }
                }
                move_arrow_geometry(&self.position.board, self.position.player, &steps, &geom)
            }
        } else {
            Vec::new()
        };
        let hover_arrow_color = self.theme_config.resolved_move_preview_arrow_color();
        let hover_arrow_opacity = self.theme_config.resolved_move_preview_arrow_opacity();
        let source_points = self
            .interaction
            .as_ref()
            .map_or_else(Vec::new, |i| i.checker_moves.keys().copied().collect());

        let snapshot = PaintSnapshot {
            before_play: (self.highlight_changes
                && effective_mode == BoardViewMode::After
                && active_visual.is_none())
            .then_some(self.position.board),
            geom,
            board_theme_builtin,
            checker_theme_id,
            cube_theme_id,
            dice_theme_id,
            flip_x,
            flip_y,
            number_player,
            number_orientation,
            static_board,
            tray_counts,
            cube_value,
            cube_owner,
            dice_entries,
            dice_split,
            side_by_owner: self.play_orientation.is_some(),
            dice_usage,
            dice_tumble_offset,
            dice_opacity,
            dice_hover: self.hover_dice,
            dice_pressed: self.pressed_dice,
            cube_hover: self.hover_cube,
            cube_pressed: self.pressed_cube,
            review_points: self.review_points,
            source_points,
            highlight_sources: self
                .interaction
                .as_ref()
                .is_some_and(|i| i.highlight_sources),
            label_steps: self.interaction.as_ref().is_some_and(|i| i.label_steps),
            motions,
            motion_before,
            motion_after,
            motion_progress,
            motion_opacity,
            arrows,
            hover_arrows,
            hover_arrow_color,
            hover_arrow_opacity,
            textures,
            last_hitboxes: Arc::clone(&self.last_hitboxes),
            last_surface_bucket: Arc::clone(&self.last_surface_bucket),
            paint_cache: Arc::clone(&self.paint_cache),
        };

        let sprites = [white_bar_sprite.clone(), black_bar_sprite.clone()];
        let sprites_changed = sprites
            .iter()
            .zip(self.checker_sprites.iter())
            .any(|(new, old)| match (new, old) {
                (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            });
        if sprites_changed {
            self.checker_sprites = sprites;
            let weak = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |_, cx| cx.emit(BoardLayoutChanged));
            });
        }
        let pips = pip_counts(&displayed_board);
        let off = borne_off_counts(&displayed_board);
        let human_is_black = self.play_orientation.is_some_and(|o| o.human == 1);

        let top_player_idx: usize = if human_is_black { 0 } else { 1 };
        let bottom_player_idx: usize = 1 - top_player_idx;
        let player_names = [&self.white_name, &self.black_name];
        let checker_palette = BuiltInThemeId::parse(self.theme_config.resolved_checker_id())
            .unwrap_or(BuiltInThemeId::Forest)
            .palette();
        let tabular_nums = FontFeatures(Arc::new(vec![("tnum".to_string(), 1)]));

        let render_player_bar = |player_idx: usize| {
            let dot_color = if player_idx == 0 {
                rgb(checker_palette.white_checker)
            } else {
                rgb(checker_palette.black_checker)
            };
            let marker_sprite = if player_idx == 0 {
                white_bar_sprite.clone()
            } else {
                black_bar_sprite.clone()
            };
            let crawford = if player_idx == 0 && context.crawford {
                format!(" · {}", self.labels.crawford)
            } else {
                String::new()
            };
            let left_label = format!(
                "{} · {}{}",
                player_names[player_idx], context.scores[player_idx], crawford
            );
            let right_label = if self.show_pip_counts {
                format!(
                    "{} {} · {} {}",
                    pips[player_idx], self.labels.pips, off[player_idx], self.labels.off
                )
            } else {
                String::new()
            };
            let marker = if let Some(sprite) = marker_sprite {
                div()
                    .w(px(15.0))
                    .h(px(15.0))
                    .flex_shrink_0()
                    .child(img(sprite).size_full())
            } else {
                div()
                    .w(px(10.0))
                    .h(px(10.0))
                    .rounded_full()
                    .bg(dot_color)
                    .border_1()
                    .border_color(rgb(0xacb9a2))
                    .flex_shrink_0()
            };
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .py(px(2.0))
                .text_xs()
                .font_features(tabular_nums.clone())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(marker)
                        .child(left_label),
                )
                .child(right_label)
        };

        let weak_board = cx.entity().downgrade();
        let fit_insets = Arc::clone(&self.fit_insets);
        let board_canvas = canvas(
            move |bounds, window, cx| {
                let (lw, lh) = snapshot.geom.dimensions();
                let transform =
                    BoardTransform::fit(bounds, lw, lh, snapshot.flip_x, snapshot.flip_y);
                let drawn = transform.board_bounds();
                let insets = [
                    f32::from(drawn.top() - bounds.top()).max(0.0),
                    f32::from(bounds.bottom() - drawn.bottom()).max(0.0),
                ];
                let insets_changed = fit_insets.lock().is_ok_and(|mut guard| {
                    let changed = guard
                        .iter()
                        .zip(insets.iter())
                        .any(|(old, new)| (old - new).abs() >= 0.5);
                    if changed {
                        *guard = insets;
                    }
                    changed
                });
                if insets_changed {
                    let weak = weak_board.clone();
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |_, cx| cx.emit(BoardLayoutChanged));
                    });
                }
                if matches!(snapshot.geom, BoardGeometry::BuiltIn)
                    && snapshot.board_theme_builtin.surface_svg().is_some()
                {
                    let field_bounds = transform.map_rect(NATIVE_FIELD);
                    let scale = window.scale_factor();
                    let bw = quantize_surface_dim(
                        (f32::from(field_bounds.size.width) * scale).ceil() as u32,
                    );
                    let bh = quantize_surface_dim(
                        (f32::from(field_bounds.size.height) * scale).ceil() as u32,
                    );
                    let packed = pack_surface_bucket(bw, bh);
                    if snapshot.last_surface_bucket.swap(packed, Ordering::AcqRel) != packed {
                        let weak = weak_board.clone();
                        cx.defer(move |cx| {
                            let _ = weak.update(cx, |_, cx| cx.notify());
                        });
                    }
                }
                let dice = dice_placements(
                    &snapshot.geom,
                    &snapshot.dice_entries,
                    snapshot.side_by_owner,
                    snapshot.dice_split,
                );
                let cube_logical = Some(cube_rect(
                    &snapshot.geom,
                    snapshot.cube_owner,
                    snapshot.textures.bgblitz_cube_dims,
                ));
                let hitboxes = BoardHitboxes::compute(
                    &snapshot.geom,
                    &transform,
                    &snapshot.static_board,
                    &snapshot.source_points,
                    &dice,
                    cube_logical,
                );
                if let Ok(mut guard) = snapshot.last_hitboxes.lock() {
                    *guard = hitboxes.clone();
                }
                (snapshot, transform, dice, cube_logical)
            },
            move |_bounds, (snapshot, transform, dice, cube_logical), window, cx| {
                paint_board(&snapshot, &transform, &dice, cube_logical, window, cx);
            },
        )
        .absolute()
        .inset_0()
        .size_full();

        let mut canvas_wrapper = div()
            .id(self.id.clone())
            .role(gpui_kit::accesskit::Role::Figure)
            .aria_label(neondojo_i18n::I18n::t(
                self.labels.locale,
                "app",
                "board.figure",
            ))
            .relative()
            .flex_1()
            .w_full()
            .min_h(px(self.min_canvas_height))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(Self::handle_right_mouse_down),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .child(board_canvas);

        if let Some(summary) = self.accessible_description.clone() {
            canvas_wrapper = canvas_wrapper.aria_description(summary);
        }
        if let Some(outline_color) = self.review_outline {
            canvas_wrapper = canvas_wrapper
                .border_2()
                .border_color(outline_color)
                .rounded(px(4.0));
        }

        let mut root = div().flex().flex_col().size_full().gap(px(4.0));
        if self.show_player_bars {
            root = root.child(render_player_bar(top_player_idx));
        }
        root = root.child(canvas_wrapper.test_support());
        if self.show_player_bars {
            root = root.child(render_player_bar(bottom_player_idx));
        }
        if self.show_move_chooser
            && let Some(chooser) = self.move_chooser(cx.entity().downgrade())
        {
            root = root.child(chooser);
        }
        root
    }
}

/// 8-layer `canvas()` paint pipeline for both built-in and BGBlitz boards.
fn paint_board(
    s: &PaintSnapshot,
    transform: &BoardTransform,
    dice: &[DiePlacement],
    cube_logical: Option<LogicalRect>,
    window: &mut Window,
    cx: &mut App,
) {
    // Layer 1 & 2: Board frame, surface/background, bar, off-tray, points, point numbers.
    match &s.geom {
        BoardGeometry::BgBlitz(metrics) => {
            if let Some(bg_img) = &s.textures.bgblitz_background {
                let board_bounds = transform.board_bounds();
                let _ = window.paint_image(
                    board_bounds,
                    board_bounds,
                    Corners::all(px(5.0)),
                    Arc::clone(bg_img),
                    0,
                    false,
                );
                if let Some(strips) = &s.textures.bgblitz_numbers {
                    for ((image, size), y) in strips.iter().zip(metrics.numbers_y) {
                        let rect = number_image_rect(metrics, s.number_orientation, y, *size);
                        let b = transform.map_rect(rect);
                        let _ = window.paint_image(
                            b,
                            b,
                            Corners::default(),
                            Arc::clone(image),
                            0,
                            false,
                        );
                    }
                }
            }
        }
        BoardGeometry::BuiltIn => {
            let pal = s.board_theme_builtin.palette();
            let mut cache = s.paint_cache.lock().expect("board paint cache lock");
            if let Some(board_img) = &s.textures.builtin_board {
                let board_bounds = transform.board_bounds();
                let _ = window.paint_image(
                    board_bounds,
                    board_bounds,
                    Corners::all(transform.scale_len(9.0)),
                    Arc::clone(board_img),
                    0,
                    false,
                );
            } else {
                let frame_bounds = transform.map_rect(LogicalRect::new(1.0, 1.0, 678.0, 468.0));
                let frame_bg = if pal.inlay.is_some() {
                    linear_gradient(
                        180.0,
                        linear_color_stop(pal.rail_highlight(), 0.0),
                        linear_color_stop(pal.rail_shadow(), 1.0),
                    )
                } else {
                    rgb(pal.frame).into()
                };
                window.paint_quad(quad(
                    frame_bounds,
                    Corners::all(transform.scale_len(14.0)),
                    frame_bg,
                    px(0.0),
                    Hsla::transparent_black(),
                    BorderStyle::Solid,
                ));

                if let Some(inlay_hex) = pal.inlay {
                    let inlay_bounds = transform.map_rect(LogicalRect::new(5.0, 5.0, 670.0, 460.0));
                    let mut inlay_color: Hsla = rgb(inlay_hex).into();
                    inlay_color.a = 0.58;
                    window.paint_quad(quad(
                        inlay_bounds,
                        Corners::all(transform.scale_len(10.0)),
                        Hsla::transparent_black(),
                        px(1.0),
                        inlay_color,
                        BorderStyle::Solid,
                    ));
                }

                let field_bounds = transform.map_rect(NATIVE_FIELD);
                window.paint_quad(quad(
                    field_bounds,
                    Corners::all(transform.scale_len(3.0)),
                    rgb(pal.felt),
                    px(0.0),
                    Hsla::transparent_black(),
                    BorderStyle::Solid,
                ));

                if let Some(surf) = &s.textures.builtin_surface {
                    let _ = window.paint_image(
                        field_bounds,
                        field_bounds,
                        Corners::all(transform.scale_len(3.0)),
                        Arc::clone(surf),
                        0,
                        false,
                    );
                }

                // Central bar and right bear-off tray.
                let bar_rect = LogicalRect::new(
                    NATIVE_WIDTH / 2.0 - NATIVE_POINT_PITCH / 2.0,
                    NATIVE_FIELD.y,
                    NATIVE_POINT_PITCH,
                    NATIVE_FIELD.height,
                );
                let bar_border = if pal.inlay.is_some() {
                    pal.rail_shadow()
                } else {
                    Hsla::transparent_black()
                };
                let bar_border_w = if pal.inlay.is_some() {
                    transform.scale_len(1.5)
                } else {
                    px(0.0)
                };
                for r in [bar_rect, NATIVE_OFF_TRAY] {
                    window.paint_quad(quad(
                        transform.map_rect(r),
                        Corners::all(transform.scale_len(3.0)),
                        rgb(pal.bar),
                        bar_border_w,
                        bar_border,
                        BorderStyle::Solid,
                    ));
                }

                // 24 alternating triangles (fallback when board WebP is unavailable).
                let cached_triangles = cache.point_triangles(transform);
                for i in 0..12usize {
                    let top_color: Hsla = rgb(if i % 2 == 1 {
                        pal.point_light
                    } else {
                        pal.point_dark
                    })
                    .into();
                    let bot_color: Hsla = rgb(if i % 2 == 1 {
                        pal.point_dark
                    } else {
                        pal.point_light
                    })
                    .into();
                    if let Some(path) = &cached_triangles.top[i] {
                        window.paint_path(path.clone(), top_color);
                    }
                    if let Some(path) = &cached_triangles.bottom[i] {
                        window.paint_path(path.clone(), bot_color);
                    }
                }
            }

            // Live GPUI point numbers stay crisp and upright under every orientation.
            let mut number_color: Hsla = rgb(pal.point_number).into();
            number_color.a = 0.88;
            let number_shadow: Hsla = if number_color.l < 0.45 {
                let mut hi: Hsla = rgb(0xffffff).into();
                hi.a = 0.32;
                hi
            } else {
                let mut sh: Hsla = rgb(0x000000).into();
                sh.a = 0.44;
                sh
            };
            let shadow_offset = transform.scale_len(0.8);
            let font_size = transform.scale_len(11.5);
            for i in 0..12usize {
                let top_pt = 13 + i as i32;
                let bot_pt = 12 - i as i32;
                let center = BoardGeometry::native_point_x(i);
                let top_label = relative_point(top_pt, s.number_player).to_string();
                let bot_label = relative_point(bot_pt, s.number_player).to_string();
                let top_pos = transform.map_point(LogicalPoint::new(center, 15.0));
                let bot_pos = transform.map_point(LogicalPoint::new(center, 455.0));

                paint_centered_text_cached(
                    window,
                    cx,
                    &mut cache,
                    &top_label,
                    point(top_pos.x, top_pos.y + shadow_offset),
                    font_size,
                    FontWeight::MEDIUM,
                    number_shadow,
                );
                paint_centered_text_cached(
                    window,
                    cx,
                    &mut cache,
                    &top_label,
                    top_pos,
                    font_size,
                    FontWeight::MEDIUM,
                    number_color,
                );
                paint_centered_text_cached(
                    window,
                    cx,
                    &mut cache,
                    &bot_label,
                    point(bot_pos.x, bot_pos.y + shadow_offset),
                    font_size,
                    FontWeight::MEDIUM,
                    number_shadow,
                );
                paint_centered_text_cached(
                    window,
                    cx,
                    &mut cache,
                    &bot_label,
                    bot_pos,
                    font_size,
                    FontWeight::MEDIUM,
                    number_color,
                );
            }
        }
    }

    // Layer 3: Static checkers on 24 points, 2 bars, and 2 bear-off trays + >5 badges.
    let mut stacks_to_draw: Vec<(i32, i32)> = POINT_COLUMNS
        .iter()
        .map(|pc| (pc.point, s.static_board[pc.point as usize]))
        .collect();
    stacks_to_draw.push((0, s.static_board[0]));
    stacks_to_draw.push((25, s.static_board[25]));
    if s.tray_counts[1] > 0 {
        stacks_to_draw.push((26, -s.tray_counts[1]));
    }
    if s.tray_counts[0] > 0 {
        stacks_to_draw.push((-1, s.tray_counts[0]));
    }

    for (pt, count) in stacks_to_draw {
        if count == 0 {
            continue;
        }
        let stack = point_stack_geometry(pt, count, &s.geom);
        let white = count > 0;
        let variant_base = if s.geom.is_bgblitz() {
            stack.column
        } else {
            pt.unsigned_abs() as usize * 3
        };
        for (i, slot) in stack.checker_rects().into_iter().enumerate() {
            paint_checker_piece(
                window,
                &s.textures,
                &s.checker_theme_id,
                s.board_theme_builtin,
                transform,
                slot,
                white,
                variant_base + i,
                1.0,
            );
            if let Some(before) = &s.before_play
                && (0..=25).contains(&pt)
            {
                let previous = before[pt as usize] * count.signum();
                if i >= previous.max(0) as usize {
                    paint_circle_stroke(
                        window,
                        transform.map_point(slot.center()),
                        transform.scale_len(slot.height.min(slot.width) * 0.43),
                        rgb(s.hover_arrow_color.fill_rgb()).into(),
                        transform.scale_len(2.5),
                    );
                }
            }
        }
        if s.highlight_sources
            && s.source_points.contains(&pt)
            && let Some(slot) = stack.checker_rects().last()
        {
            let center = transform.map_point(slot.center());
            let radius = px(slot.width * transform.scale * 0.44);
            paint_circle_stroke(window, center, radius, rgb(0x10291c).into(), px(4.));
            paint_circle_stroke(
                window,
                center,
                radius,
                rgb(s.hover_arrow_color.fill_rgb()).into(),
                px(2.),
            );
        }
        if let Some(badge_center) = stack.badge_center() {
            let mut cache = s.paint_cache.lock().expect("board paint cache lock");
            let badge_theme =
                BuiltInThemeId::parse(&s.checker_theme_id).unwrap_or(s.board_theme_builtin);
            paint_stack_badge(
                window,
                cx,
                &mut cache,
                &s.geom,
                badge_theme,
                transform,
                badge_center,
                stack.width,
                stack.total,
                white,
            );
        }
    }

    // Ring the innermost checker slot at the rail, even when the point is empty.
    // The same absolute stack geometry handles both orientations and artwork families.
    if let Some((points, color)) = &s.review_points {
        for (pt, &marked) in points.iter().enumerate() {
            if !marked {
                continue;
            }
            let stack = point_stack_geometry(pt as i32, s.static_board[pt], &s.geom);
            let center = transform.map_point(LogicalPoint::new(
                stack.x + stack.width / 2.,
                stack.y + stack.height / 2.,
            ));
            let radius = transform.scale_len(stack.width.min(stack.height) * 0.43);
            paint_circle_stroke(window, center, radius, rgb(0x151515).into(), px(3.));
            paint_circle_stroke(window, center, radius, *color, px(1.7));
        }
    }

    // Layer 5: Doubling cube (with hover lift + shadow + active press).
    if let Some(cube_rect_logical) = cube_logical {
        let lift_y = if s.cube_pressed {
            1.0
        } else if s.cube_hover {
            -3.0
        } else {
            0.0
        };
        let scale_mul = if s.cube_pressed {
            0.97
        } else if s.cube_hover {
            1.04
        } else {
            1.0
        };
        let mut bounds = transform.map_rect(cube_rect_logical);
        bounds = scale_bounds_about_center(bounds, scale_mul);
        bounds.origin.y += px(lift_y);

        if s.cube_hover && !s.cube_pressed {
            window.paint_drop_shadows(
                bounds,
                Corners::all(px(4.0)),
                &[BoxShadow {
                    color: rgba(0x00000073).into(),
                    offset: point(px(0.0), px(4.0)),
                    blur_radius: px(2.0),
                    spread_radius: px(0.0),
                    inset: false,
                }],
            );
        }

        if let Some(face_img) = &s.textures.bgblitz_cube_face {
            let _ = window.paint_image(
                bounds,
                bounds,
                Corners::default(),
                Arc::clone(face_img),
                0,
                false,
            );
        } else {
            let cube_builtin =
                BuiltInThemeId::parse(&s.cube_theme_id).unwrap_or(BuiltInThemeId::Forest);
            if let Some(body) = &s.textures.builtin_cube {
                let sprite_bounds = scale_bounds_about_center(bounds, 1.0 / BUILTIN_CUBE_BODY_FRAC);
                let _ = window.paint_image(
                    sprite_bounds,
                    sprite_bounds,
                    Corners::default(),
                    Arc::clone(body),
                    0,
                    false,
                );
            }
            // Faces 1..=64 have their 3D engraved numerals baked into the WebP;
            // only overlay live text for rare higher money cubes (> 64).
            if s.cube_value > 64 {
                let numeral = s.cube_value.to_string();
                let font_px = f32::from(bounds.size.height)
                    * (62.0_f32.min(144.0 / numeral.len().max(1) as f32) / 100.0);
                let mut cache = s.paint_cache.lock().expect("board paint cache lock");
                paint_centered_text_cached(
                    window,
                    cx,
                    &mut cache,
                    &numeral,
                    bounds.center(),
                    px(font_px),
                    FontWeight::SEMIBOLD,
                    rgb(cube_builtin.palette().cube_numeral).into(),
                );
            }
        }
    }

    // Layer 6: Dice pair / opening split dice (with half-used double masking & hover lift).
    let lift_y = if s.dice_pressed {
        1.0
    } else if s.dice_hover {
        -3.0
    } else {
        0.0
    };
    let dice_scale_mul = if s.dice_pressed {
        0.97
    } else if s.dice_hover {
        1.04
    } else {
        1.0
    };
    for die in dice {
        let usage = s
            .dice_usage
            .get(die.index)
            .copied()
            .unwrap_or(DieUsage::Unused);
        let mut rect = die.rect;
        rect.x += s.dice_tumble_offset.0;
        rect.y += s.dice_tumble_offset.1;
        let mut bounds = transform.map_rect(rect);
        bounds = scale_bounds_about_center(bounds, dice_scale_mul);
        bounds.origin.y += px(lift_y);

        if s.dice_hover && !s.dice_pressed {
            window.paint_drop_shadows(
                bounds,
                Corners::all(px(5.0)),
                &[BoxShadow {
                    color: rgba(0x00000073).into(),
                    offset: point(px(0.0), px(4.0)),
                    blur_radius: px(2.0),
                    spread_radius: px(0.0),
                    inset: false,
                }],
            );
        }

        let face_idx = die.value.unwrap_or(1).clamp(1, 6) as usize - 1;
        let bgblitz_die = if die.owner == 0 {
            s.textures.bgblitz_white_dice.as_ref()
        } else {
            s.textures.bgblitz_black_dice.as_ref()
        }
        .map(|faces| {
            (
                Arc::clone(&faces[face_idx].0),
                Arc::clone(&faces[face_idx].1),
            )
        });

        let builtin_die = if die.value.is_some() {
            if die.owner == 0 {
                s.textures.builtin_white_dice.as_ref()
            } else {
                s.textures.builtin_black_dice.as_ref()
            }
            .map(|faces| {
                (
                    Arc::clone(&faces[face_idx].0),
                    Arc::clone(&faces[face_idx].1),
                )
            })
        } else {
            None
        };

        if let Some((full_img, dim_img, sprite_bounds)) =
            bgblitz_die.map(|(f, d)| (f, d, bounds)).or_else(|| {
                builtin_die.map(|(f, d)| {
                    (
                        f,
                        d,
                        scale_bounds_about_center(bounds, 1.0 / BUILTIN_DIE_BODY_FRAC),
                    )
                })
            })
        {
            // Each half is drawn on its own so a double can show used, open
            // and blocked moves together. Blocked halves are greyed out.
            let [left, right] = usage.halves();
            let half_w = sprite_bounds.size.width / 2.0;
            let left_clip = Bounds {
                origin: sprite_bounds.origin,
                size: size(half_w, sprite_bounds.size.height),
            };
            let right_clip = Bounds {
                origin: point(sprite_bounds.origin.x + half_w, sprite_bounds.origin.y),
                size: size(sprite_bounds.size.width - half_w, sprite_bounds.size.height),
            };
            let halves = if left == right {
                vec![(sprite_bounds, left)]
            } else {
                vec![(left_clip, left), (right_clip, right)]
            };
            for (clip, state) in halves {
                let (image, grayscale) = match state {
                    DieHalf::Unused if die.value.is_none() => (Arc::clone(&dim_img), false),
                    DieHalf::Unused => (Arc::clone(&full_img), false),
                    DieHalf::Used => (Arc::clone(&dim_img), false),
                    DieHalf::Blocked => (Arc::clone(&full_img), true),
                };
                let _ = window.paint_image(
                    clip,
                    sprite_bounds,
                    Corners::default(),
                    image,
                    0,
                    grayscale,
                );
            }
        } else {
            let die_builtin =
                BuiltInThemeId::parse(&s.dice_theme_id).unwrap_or(BuiltInThemeId::Forest);
            let base_alpha = if die.value.is_none() {
                0.25
            } else {
                s.dice_opacity
            };
            paint_themed_die(
                window,
                bounds,
                die_builtin,
                die.owner == 0,
                die.value,
                usage,
                base_alpha,
                s.dice_hover,
            );
        }
    }

    // Layer 7: In-flight animated checkers (`PlayCheckerMotion`).
    for motion in &s.motions {
        let start = checker_center(&s.motion_before, motion.from, motion.player, &s.geom);
        let end = checker_center(&s.motion_after, motion.to, motion.player, &s.geom);
        let cx_pos = start.x + (end.x - start.x) * s.motion_progress;
        let cy_pos = start.y + (end.y - start.y) * s.motion_progress;
        let stack = point_stack_geometry(
            motion.from,
            if motion.player == 0 { 1 } else { -1 },
            &s.geom,
        );
        let slot = LogicalRect::new(
            cx_pos - stack.width / 2.0,
            cy_pos - stack.height / 2.0,
            stack.width,
            stack.height,
        );
        let src_count = if (0..=25).contains(&motion.from) {
            s.motion_before[motion.from as usize].unsigned_abs() as usize
        } else {
            1
        };
        let top_idx = src_count.min(5).saturating_sub(1);
        let variant = if s.geom.is_bgblitz() {
            stack.column
        } else {
            motion.from.unsigned_abs() as usize
        } + top_idx;

        paint_checker_piece(
            window,
            &s.textures,
            &s.checker_theme_id,
            s.board_theme_builtin,
            transform,
            slot,
            motion.player == 0,
            variant,
            s.motion_opacity,
        );
    }

    // Layer 8: Move preview quadratic Bézier arrows and interactive hover arrows.
    if !s.arrows.is_empty() {
        let arrow_scale = s.geom.arrow_scale() * transform.scale;
        paint_move_arrows(
            window,
            transform,
            arrow_scale,
            &s.arrows,
            0x10291c,
            0xfffde8,
            0x28be68,
            1.0,
            false,
        );
    } else if !s.hover_arrows.is_empty() {
        let arrow_scale = s.geom.arrow_scale() * transform.scale;
        paint_move_arrows(
            window,
            transform,
            arrow_scale,
            &s.hover_arrows,
            s.hover_arrow_color.outline_rgb(),
            s.hover_arrow_color.halo_rgb(),
            s.hover_arrow_color.fill_rgb(),
            s.hover_arrow_opacity,
            s.label_steps,
        );
        if s.label_steps && s.hover_arrow_opacity > 0. {
            let mut cache = s.paint_cache.lock().expect("board paint cache lock");
            for arrow in &s.hover_arrows {
                let step = arrow.step;
                let center = transform.map_point(arrow.end);
                let label = if step.hit {
                    format!("{}*", step.die)
                } else {
                    step.die.to_string()
                };
                let radius = px((10. * arrow_scale).clamp(8., 14.));
                paint_circle(
                    window,
                    center,
                    radius,
                    rgb(0x10291c).into(),
                    Some((rgb(0xfffde8).into(), px(1.))),
                );
                paint_centered_text_cached(
                    window,
                    cx,
                    &mut cache,
                    &label,
                    center,
                    radius * 1.2,
                    FontWeight::BOLD,
                    rgb(0xfffde8).into(),
                );
            }
        }
    }
}

/// Paints quadratic Bézier move-preview arrows in the NeonDojo 3-layer style
/// (dark outer outline, light inner halo, vivid fill) as unified closed
/// contours so the shaft terminates cleanly into the arrowhead base with no
/// underlying line protruding past the tip or cutting across the neck.
///
/// Chained arrows are painted in reverse order so each earlier arrowhead sits
/// cleanly on top of the following arrow's start. Translucent arrows use
/// `EvenOdd` non-overlapping rings so every pixel is composited once at the
/// requested opacity.
#[allow(clippy::too_many_arguments)]
fn paint_move_arrows(
    window: &mut Window,
    transform: &BoardTransform,
    arrow_scale: f32,
    arrows: &[ArrowGeometry],
    outline_rgb: u32,
    halo_rgb: u32,
    fill_rgb: u32,
    opacity: f32,
    distinguish_steps: bool,
) {
    let alpha = opacity.clamp(0.0, 1.0);
    if alpha <= 0.0 || arrow_scale <= 0.0 {
        return;
    }
    for idx in (0..arrows.len()).rev() {
        let alpha = if distinguish_steps && idx > 0 {
            alpha * 0.52
        } else {
            alpha
        };
        let opaque = alpha >= 0.999;
        let mut dark: Hsla = rgb(outline_rgb).into();
        let mut light: Hsla = rgb(halo_rgb).into();
        let mut fill_color: Hsla = rgb(fill_rgb).into();
        if !opaque {
            dark.a *= alpha;
            light.a *= alpha;
            fill_color.a *= alpha;
        }

        let arrow = &arrows[idx];
        let p0 = transform.map_point(arrow.start);
        let ctrl = transform.map_point(arrow.control);
        let p1 = transform.map_point(arrow.end);
        let chained_from_prev = idx > 0
            && (arrow.start.x - arrows[idx - 1].end.x).hypot(arrow.start.y - arrows[idx - 1].end.y)
                < 1.0;

        let outer = build_arrow_contour(
            p0,
            ctrl,
            p1,
            arrow_scale,
            3.0 * arrow_scale,
            chained_from_prev,
        );
        let mid = build_arrow_contour(
            p0,
            ctrl,
            p1,
            arrow_scale,
            1.5 * arrow_scale,
            chained_from_prev,
        );
        let inner = build_arrow_contour(p0, ctrl, p1, arrow_scale, 0.0, chained_from_prev);

        if opaque {
            paint_filled_contours(window, &[&outer], dark);
            paint_filled_contours(window, &[&mid], light);
            paint_filled_contours(window, &[&inner], fill_color);
        } else {
            paint_filled_contours(window, &[&outer, &mid], dark);
            paint_filled_contours(window, &[&mid, &inner], light);
            paint_filled_contours(window, &[&inner], fill_color);
        }
    }
}

fn paint_filled_contours(window: &mut Window, contours: &[&[Point<Pixels>]], color: Hsla) {
    let mut builder = PathBuilder::fill();
    let mut added = false;
    for pts in contours {
        if let Some((&first, rest)) = pts.split_first() {
            builder.move_to(first);
            for &pt in rest {
                builder.line_to(pt);
            }
            builder.close();
            added = true;
        }
    }
    if added && let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

/// Builds a single closed screen-space silhouette for a curved arrow (shaft +
/// round tail cap + arrowhead) expanded uniformly outward by `expand` pixels.
fn build_arrow_contour(
    p0: Point<Pixels>,
    ctrl: Point<Pixels>,
    p1: Point<Pixels>,
    scale: f32,
    expand: f32,
    chained_from_prev: bool,
) -> Vec<Point<Pixels>> {
    #[inline]
    fn quad_pt(p0: (f32, f32), ctrl: (f32, f32), p1: (f32, f32), t: f32) -> (f32, f32) {
        let u = 1.0 - t;
        (
            u * u * p0.0 + 2.0 * u * t * ctrl.0 + t * t * p1.0,
            u * u * p0.1 + 2.0 * u * t * ctrl.1 + t * t * p1.1,
        )
    }

    #[inline]
    fn quad_tan(p0: (f32, f32), ctrl: (f32, f32), p1: (f32, f32), t: f32) -> (f32, f32) {
        let u = 1.0 - t;
        (
            2.0 * u * (ctrl.0 - p0.0) + 2.0 * t * (p1.0 - ctrl.0),
            2.0 * u * (ctrl.1 - p0.1) + 2.0 * t * (p1.1 - ctrl.1),
        )
    }

    #[inline]
    fn norm(v: (f32, f32)) -> (f32, f32) {
        let len = v.0.hypot(v.1);
        if len < 1e-6 {
            (1.0, 0.0)
        } else {
            (v.0 / len, v.1 / len)
        }
    }

    #[inline]
    fn left_n(v: (f32, f32)) -> (f32, f32) {
        (-v.1, v.0)
    }

    fn push_arc(
        out: &mut Vec<Point<Pixels>>,
        center: (f32, f32),
        radius: f32,
        n_from: (f32, f32),
        n_to: (f32, f32),
        steps: usize,
        skip_ends: bool,
    ) {
        if radius <= 1e-4 {
            if !skip_ends {
                out.push(point(px(center.0), px(center.1)));
            }
            return;
        }
        let a0 = n_from.1.atan2(n_from.0);
        let a1 = n_to.1.atan2(n_to.0);
        let mut delta = a1 - a0;
        while delta < 0.0 {
            delta += std::f32::consts::TAU;
        }
        let start_i = usize::from(skip_ends);
        let end_i = if skip_ends {
            steps.saturating_sub(1)
        } else {
            steps
        };
        for i in start_i..=end_i {
            let a = a0 + delta * (i as f32 / steps as f32);
            out.push(point(
                px(center.0 + a.cos() * radius),
                px(center.1 + a.sin() * radius),
            ));
        }
    }

    let p0 = (f32::from(p0.x), f32::from(p0.y));
    let ctrl = (f32::from(ctrl.x), f32::from(ctrl.y));
    let p1 = (f32::from(p1.x), f32::from(p1.y));

    let head_len = ARROW_HEAD_LENGTH * scale;
    let head_wing = ARROW_HEAD_WING * scale;
    let r_shaft = 2.0 * scale + expand;

    let chord = (p1.0 - p0.0).hypot(p1.1 - p0.1);
    let arrowhead_only = |u: (f32, f32)| -> Vec<Point<Pixels>> {
        let neck = (p1.0 - u.0 * head_len, p1.1 - u.1 * head_len);
        let lu = left_n(u);
        let neg_u = (-u.0, -u.1);
        let hl = (neck.0 + lu.0 * head_wing, neck.1 + lu.1 * head_wing);
        let hr = (neck.0 - lu.0 * head_wing, neck.1 - lu.1 * head_wing);
        let n_left = norm(left_n((p1.0 - hl.0, p1.1 - hl.1)));
        let n_right = norm(left_n((hr.0 - p1.0, hr.1 - p1.1)));
        let mut pts = Vec::with_capacity(24);
        push_arc(&mut pts, hr, expand, neg_u, n_right, 5, false);
        push_arc(&mut pts, p1, expand, n_right, n_left, 7, false);
        push_arc(&mut pts, hl, expand, n_left, neg_u, 5, false);
        pts
    };

    if chord <= head_len + 6.0 * scale {
        let u = norm((p1.0 - p0.0, p1.1 - p0.1));
        return arrowhead_only(u);
    }

    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    for _ in 0..18 {
        let mid = 0.5 * (lo + hi);
        let q = quad_pt(p0, ctrl, p1, mid);
        if (p1.0 - q.0).hypot(p1.1 - q.1) > head_len {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let t_neck = 0.5 * (lo + hi);
    let neck = quad_pt(p0, ctrl, p1, t_neck);

    let mut t_start = 0.0_f32;
    if chained_from_prev && (neck.0 - p0.0).hypot(neck.1 - p0.1) > 9.5 * scale {
        let trim = 3.5 * scale;
        let mut s_lo = 0.0_f32;
        let mut s_hi = t_neck;
        for _ in 0..16 {
            let mid = 0.5 * (s_lo + s_hi);
            let q = quad_pt(p0, ctrl, p1, mid);
            if (q.0 - p0.0).hypot(q.1 - p0.1) < trim {
                s_lo = mid;
            } else {
                s_hi = mid;
            }
        }
        t_start = 0.5 * (s_lo + s_hi);
    }

    let start_pt = quad_pt(p0, ctrl, p1, t_start);
    let u = norm((p1.0 - neck.0, p1.1 - neck.1));
    if (neck.0 - start_pt.0).hypot(neck.1 - start_pt.1) <= 6.0 * scale {
        return arrowhead_only(u);
    }

    let lu = left_n(u);
    let neg_u = (-u.0, -u.1);
    let hl = (neck.0 + lu.0 * head_wing, neck.1 + lu.1 * head_wing);
    let hr = (neck.0 - lu.0 * head_wing, neck.1 - lu.1 * head_wing);
    let n_left = norm(left_n((p1.0 - hl.0, p1.1 - hl.1)));
    let n_right = norm(left_n((hr.0 - p1.0, hr.1 - p1.1)));
    let back_exp = (neck.0 - u.0 * expand, neck.1 - u.1 * expand);

    let signed_past_back =
        |pt: (f32, f32)| -> f32 { (pt.0 - back_exp.0) * u.0 + (pt.1 - back_exp.1) * u.1 };

    const SAMPLES: usize = 24;
    let t_max = (t_neck + 0.12).min(0.98);
    let mut left_raw = Vec::with_capacity(SAMPLES + 1);
    let mut right_raw = Vec::with_capacity(SAMPLES + 1);
    for i in 0..=SAMPLES {
        let t = t_start + (t_max - t_start) * (i as f32 / SAMPLES as f32);
        let q = quad_pt(p0, ctrl, p1, t);
        let tan = norm(quad_tan(p0, ctrl, p1, t));
        let nl = left_n(tan);
        left_raw.push((q.0 + nl.0 * r_shaft, q.1 + nl.1 * r_shaft));
        right_raw.push((q.0 - nl.0 * r_shaft, q.1 - nl.1 * r_shaft));
    }

    let clamp_join = |pt: (f32, f32), side_sign: f32| -> (f32, f32) {
        let raw_lat = (pt.0 - back_exp.0) * lu.0 + (pt.1 - back_exp.1) * lu.1;
        let max_lat = (head_wing - 0.1 * scale).max(0.0);
        let lat = if side_sign > 0.0 {
            raw_lat.clamp(0.0, max_lat)
        } else {
            raw_lat.clamp(-max_lat, 0.0)
        };
        (back_exp.0 + lu.0 * lat, back_exp.1 + lu.1 * lat)
    };

    let clip_side = |raw: &[(f32, f32)], side_sign: f32| -> (Vec<(f32, f32)>, (f32, f32)) {
        let mut kept = Vec::with_capacity(raw.len());
        let mut join = None;
        for (i, &pt) in raw.iter().enumerate() {
            let d = signed_past_back(pt);
            if d < 0.0 {
                kept.push(pt);
            } else {
                join = if i > 0 {
                    let prev = raw[i - 1];
                    let d_prev = signed_past_back(prev);
                    let denom = d - d_prev;
                    let frac = if denom > 1e-6 { (-d_prev) / denom } else { 0.0 };
                    Some(clamp_join(
                        (
                            prev.0 + (pt.0 - prev.0) * frac,
                            prev.1 + (pt.1 - prev.1) * frac,
                        ),
                        side_sign,
                    ))
                } else {
                    Some(clamp_join(
                        (
                            back_exp.0 + lu.0 * (side_sign * r_shaft),
                            back_exp.1 + lu.1 * (side_sign * r_shaft),
                        ),
                        side_sign,
                    ))
                };
                break;
            }
        }
        let join = join.unwrap_or_else(|| {
            clamp_join(
                (
                    back_exp.0 + lu.0 * (side_sign * r_shaft),
                    back_exp.1 + lu.1 * (side_sign * r_shaft),
                ),
                side_sign,
            )
        });
        (kept, join)
    };

    let (left_kept, left_join) = clip_side(&left_raw, 1.0);
    let (right_kept, right_join) = clip_side(&right_raw, -1.0);

    let mut pts = Vec::with_capacity(left_kept.len() + right_kept.len() + 32);
    pts.push(point(px(left_join.0), px(left_join.1)));
    for &(x, y) in left_kept.iter().rev() {
        pts.push(point(px(x), px(y)));
    }

    let start_tan = norm(quad_tan(p0, ctrl, p1, t_start));
    let nl0 = left_n(start_tan);
    let nr0 = (-nl0.0, -nl0.1);
    push_arc(&mut pts, start_pt, r_shaft, nl0, nr0, 8, true);

    for &(x, y) in &right_kept {
        pts.push(point(px(x), px(y)));
    }
    pts.push(point(px(right_join.0), px(right_join.1)));
    push_arc(&mut pts, hr, expand, neg_u, n_right, 5, false);
    push_arc(&mut pts, p1, expand, n_right, n_left, 7, false);
    push_arc(&mut pts, hl, expand, n_left, neg_u, 5, false);
    pts
}

#[allow(clippy::too_many_arguments)]
fn paint_checker_piece(
    window: &mut Window,
    textures: &FrameThemeTextures,
    checker_theme_id: &str,
    board_builtin: BuiltInThemeId,
    transform: &BoardTransform,
    slot: LogicalRect,
    white: bool,
    variant: usize,
    opacity: f32,
) {
    let bg_list = if white {
        textures.bgblitz_white_checkers.as_deref()
    } else {
        textures.bgblitz_black_checkers.as_deref()
    };
    if let Some(list) = bg_list
        && !list.is_empty()
    {
        let (img, (iw, ih)) = &list[variant % list.len()];
        let face = checker_face_rect(slot, *iw, *ih);
        let b = transform.map_rect(face);
        let _ = window.paint_image(b, b, Corners::default(), Arc::clone(img), 0, false);
        return;
    }

    let checker_builtin = BuiltInThemeId::parse(checker_theme_id).unwrap_or(BuiltInThemeId::Forest);
    let builtin_pair = if white {
        textures.builtin_white_checkers.as_ref()
    } else {
        textures.builtin_black_checkers.as_ref()
    };
    if let Some(variants) = builtin_pair {
        let face = checker_face_rect(slot, 192.0, 192.0);
        let b =
            scale_bounds_about_center(transform.map_rect(face), 1.0 / BUILTIN_CHECKER_BODY_FRAC);
        let _ = window.paint_image(
            b,
            b,
            Corners::default(),
            Arc::clone(&variants[variant % variants.len()]),
            0,
            false,
        );
        return;
    }

    // Flat built-in vector checker (forest / walnut / slate).
    let pal = checker_builtin.palette();
    let board_pal = board_builtin.palette();
    let mut fill_col: Hsla = rgb(if white {
        pal.white_checker
    } else {
        pal.black_checker
    })
    .into();
    fill_col.a *= opacity;

    let mut stroke_col: Hsla = if let Some(inlay) = board_pal.inlay {
        crate::themes::srgb_mix(board_pal.black_checker, inlay, 0.48)
    } else if white {
        rgb(0xb4b4a0).into()
    } else {
        rgb(0x1c362b).into()
    };
    stroke_col.a *= opacity;

    let center = transform.map_point(slot.center());
    let radius = transform.scale_len((slot.height / 2.0 - 0.75).max(1.0));
    paint_circle(
        window,
        center,
        radius,
        fill_col,
        Some((stroke_col, transform.scale_len(1.5))),
    );

    let mut ring_col: Hsla = rgb(0x97ab7e).into();
    ring_col.a = 0.35 * opacity;
    paint_circle_stroke(
        window,
        center,
        transform.scale_len(slot.height * 0.34),
        ring_col,
        transform.scale_len(0.8),
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_stack_badge(
    window: &mut Window,
    cx: &mut App,
    cache: &mut BoardPaintCache,
    geom: &BoardGeometry,
    board_builtin: BuiltInThemeId,
    transform: &BoardTransform,
    center: LogicalPoint,
    checker_width: f32,
    total: usize,
    white: bool,
) {
    let screen_center = transform.map_point(center);
    let label = total.to_string();
    match geom {
        BoardGeometry::BgBlitz(_) => {
            paint_circle(
                window,
                screen_center,
                transform.scale_len(checker_width * 0.2),
                rgb(0xfffbed).into(),
                Some((rgb(0x172b22).into(), transform.scale_len(2.0))),
            );
            paint_centered_text_cached(
                window,
                cx,
                cache,
                &label,
                screen_center,
                transform.scale_len(checker_width * 0.23),
                FontWeight::BOLD,
                rgb(0x172b22).into(),
            );
        }
        BoardGeometry::BuiltIn => {
            let pal = board_builtin.palette();
            let (mut pill_bg, text_color): (Hsla, Hsla) = if white {
                (rgb(pal.white_checker).into(), rgb(pal.black_checker).into())
            } else {
                (rgb(pal.black_checker).into(), rgb(pal.white_checker).into())
            };
            pill_bg.a = 0.78;
            let mut pill_ring = text_color;
            pill_ring.a = 0.28;
            paint_circle(
                window,
                screen_center,
                transform.scale_len(checker_width * 0.28),
                pill_bg,
                Some((pill_ring, transform.scale_len(1.0))),
            );
            paint_centered_text_cached(
                window,
                cx,
                cache,
                &label,
                screen_center,
                transform.scale_len(14.5),
                FontWeight::BOLD,
                text_color,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_themed_die(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    theme: BuiltInThemeId,
    light: bool,
    value: Option<u8>,
    usage: DieUsage,
    base_alpha: f32,
    hovered: bool,
) {
    let pal = theme.palette();
    let (edge_a, edge_b) = pal.die_edge_stops(light);
    let (face_a, face_b) = pal.die_face_stops(light);
    let ink: Hsla = rgb(if light { 0x19221e } else { 0xfff9e5 }).into();

    let draw_with_alpha = |window: &mut Window, alpha: f32, grey: bool| {
        let mut e0 = edge_a;
        let mut e1 = edge_b;
        let mut f0 = face_a;
        let mut f1 = face_b;
        let mut pip_col = ink;
        if grey {
            for color in [&mut e0, &mut e1, &mut f0, &mut f1, &mut pip_col] {
                color.s = 0.0;
            }
        }
        e0.a *= alpha;
        e1.a *= alpha;
        f0.a *= alpha;
        f1.a *= alpha;
        pip_col.a *= alpha;

        let radius = bounds.size.width * (10.0 / 64.0);
        window.paint_quad(quad(
            bounds,
            Corners::all(radius),
            linear_gradient(
                144.0,
                linear_color_stop(e0, 0.0),
                linear_color_stop(e1, 1.0),
            ),
            px(0.0),
            Hsla::transparent_black(),
            BorderStyle::Solid,
        ));

        let inset = bounds.size.width * (2.5 / 64.0);
        let face_bounds = Bounds {
            origin: point(bounds.origin.x + inset, bounds.origin.y + inset),
            size: size(
                bounds.size.width - inset * 2.0,
                bounds.size.height - inset * 2.0,
            ),
        };
        window.paint_quad(quad(
            face_bounds,
            Corners::all(face_bounds.size.width * 0.28),
            linear_gradient(
                156.0,
                linear_color_stop(f0, 0.0),
                linear_color_stop(f1, 1.0),
            ),
            px(0.0),
            Hsla::transparent_black(),
            BorderStyle::Solid,
        ));

        let pips: &[usize] = match value {
            Some(1) => &[4],
            Some(2) => &[2, 6],
            Some(3) => &[2, 4, 6],
            Some(4) => &[0, 2, 6, 8],
            Some(5) => &[0, 2, 4, 6, 8],
            Some(6) => &[0, 2, 3, 5, 6, 8],
            _ => &[],
        };
        let pip_r = bounds.size.width * (7.1 / 64.0);
        for &cell in pips {
            let cx = f32::from(bounds.origin.x)
                + f32::from(bounds.size.width) * ((16.0 + (cell % 3) as f32 * 16.0) / 64.0);
            let cy = f32::from(bounds.origin.y)
                + f32::from(bounds.size.height) * ((16.0 + (cell / 3) as f32 * 16.0) / 64.0);
            paint_circle(window, point(px(cx), px(cy)), pip_r, pip_col, None);
        }
        if value.is_none() {
            let dash_w = bounds.size.width * (14.0 / 64.0);
            let dash_h = bounds.size.height * (3.0 / 64.0);
            let dash = Bounds {
                origin: point(
                    bounds.center().x - dash_w / 2.0,
                    bounds.center().y - dash_h / 2.0,
                ),
                size: size(dash_w, dash_h),
            };
            window.paint_quad(fill(dash, pip_col));
        }
    };

    let draw_half = |window: &mut Window, state: DieHalf| match state {
        DieHalf::Unused => draw_with_alpha(window, base_alpha, false),
        DieHalf::Used => {
            let used_alpha = if hovered { 0.55 } else { 0.28 };
            draw_with_alpha(window, base_alpha * used_alpha, false);
        }
        DieHalf::Blocked => draw_with_alpha(window, base_alpha * BLOCKED_DIE_ALPHA, true),
    };
    let [left, right] = usage.halves();
    if left == right {
        draw_half(window, left);
    } else {
        let half_w = bounds.size.width / 2.0;
        let left_mask = gpui_kit::ContentMask {
            bounds: Bounds {
                origin: bounds.origin,
                size: size(half_w, bounds.size.height),
            },
        };
        let right_mask = gpui_kit::ContentMask {
            bounds: Bounds {
                origin: point(bounds.origin.x + half_w, bounds.origin.y),
                size: size(bounds.size.width - half_w, bounds.size.height),
            },
        };
        window.with_content_mask(Some(left_mask), |window| draw_half(window, left));
        window.with_content_mask(Some(right_mask), |window| draw_half(window, right));
    }
}

/// Opacity of a greyed-out die that cannot be played.
const BLOCKED_DIE_ALPHA: f32 = 0.7;

fn build_triangle_path(a: Point<Pixels>, b: Point<Pixels>, c: Point<Pixels>) -> Option<Path> {
    let mut builder = PathBuilder::fill();
    builder.move_to(a);
    builder.line_to(b);
    builder.line_to(c);
    builder.close();
    builder.build().ok()
}

fn paint_triangle(
    window: &mut Window,
    a: Point<Pixels>,
    b: Point<Pixels>,
    c: Point<Pixels>,
    color: Hsla,
) {
    if let Some(path) = build_triangle_path(a, b, c) {
        window.paint_path(path, color);
    }
}

/// Paints a filled circle around `center`, with an optional outline of the given color and width.
pub fn paint_circle(
    window: &mut Window,
    center: Point<Pixels>,
    radius: Pixels,
    fill_color: Hsla,
    stroke: Option<(Hsla, Pixels)>,
) {
    let d = radius * 2.0;
    let bounds = Bounds {
        origin: point(center.x - radius, center.y - radius),
        size: size(d, d),
    };
    let (border_color, border_width) = stroke.unwrap_or((Hsla::transparent_black(), px(0.0)));
    window.paint_quad(quad(
        bounds,
        Corners::all(radius),
        fill_color,
        border_width,
        border_color,
        BorderStyle::Solid,
    ));
}

fn paint_circle_stroke(
    window: &mut Window,
    center: Point<Pixels>,
    radius: Pixels,
    color: Hsla,
    width: Pixels,
) {
    paint_circle(
        window,
        center,
        radius,
        Hsla::transparent_black(),
        Some((color, width)),
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_centered_text_cached(
    window: &mut Window,
    cx: &mut App,
    cache: &mut BoardPaintCache,
    text: &str,
    center: Point<Pixels>,
    font_size: Pixels,
    weight: FontWeight,
    color: Hsla,
) {
    if text.is_empty() || f32::from(font_size) < 3.0 {
        return;
    }
    let shaped = cache.shaped_line(window, text, font_size, weight, color);
    let line_h = font_size * 1.15;
    let origin = point(center.x - shaped.width / 2.0, center.y - line_h / 2.0);
    let _ = shaped.paint(origin, line_h, TextAlign::Left, None, window, cx);
}

fn scale_bounds_about_center(bounds: Bounds<Pixels>, factor: f32) -> Bounds<Pixels> {
    if (factor - 1.0).abs() < 1e-4 {
        return bounds;
    }
    let c = bounds.center();
    let nw = bounds.size.width * factor;
    let nh = bounds.size.height * factor;
    Bounds {
        origin: point(c.x - nw / 2.0, c.y - nh / 2.0),
        size: size(nw, nh),
    }
}

/// Fixed legal preview position used for Settings → Board gallery thumbnails
/// (checkers on points, both bars, and both bear-off trays).
const GALLERY_PREVIEW_BOARD: [i32; 26] = [
    -1, -1, 0, 0, 0, 0, 5, 0, 3, 0, 0, 0, -4, 4, 0, 0, 0, -3, 0, -5, 0, 0, 0, 0, 1, 1,
];

/// Optional artwork overrides for rendering a mixed-theme miniature preview in
/// [`BoardGalleryTile::render_composite_with_badge`].
#[derive(Clone, Default)]
pub struct BoardGalleryOverrides {
    pub checker_theme: Option<BuiltInThemeId>,
    pub checker_bgblitz: Option<BgBlitzThemeEntry>,
    pub cube_theme: Option<BuiltInThemeId>,
    pub dice_theme: Option<BuiltInThemeId>,
}

fn ensure_builtin_gallery_assets(
    theme: BuiltInThemeId,
    cx: &mut App,
) -> Option<BuiltInGalleryAssets> {
    let _ = cx.try_global::<BoardAtlasGeneration>();
    let cached = try_builtin_gallery_assets(theme);
    if cached.is_none() && claim_builtin_gallery_decode(theme) {
        let bg = cx.background_executor().spawn(async move {
            let _ = decode_builtin_gallery_assets(theme);
        });
        cx.spawn(async move |cx| {
            bg.await;
            cx.update(|cx| {
                BoardAtlasGeneration::bump(cx);
                cx.refresh_windows();
            });
        })
        .detach();
    }
    cached
}

/// Paints a full 1:1 miniature built-in board preview for Settings → Board
/// gallery tiles:
/// frame, rail gradient & inlay, felt + `resvg` surface texture, bar, bear-off
/// tray, 24 alternating points, all preview checkers (points, bars & trays),
/// doubling cube, and themed dice.
#[allow(clippy::too_many_arguments)]
fn paint_builtin_gallery_preview(
    theme: BuiltInThemeId,
    checker_theme: BuiltInThemeId,
    dice_theme: BuiltInThemeId,
    bounds: Bounds<Pixels>,
    surface_assets: Option<&BuiltInGalleryAssets>,
    checker_assets: Option<&BuiltInGalleryAssets>,
    checker_bgblitz: Option<&BgBlitzThemeEntry>,
    cube_assets: Option<&BuiltInGalleryAssets>,
    dice_assets: Option<&BuiltInGalleryAssets>,
    window: &mut Window,
) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w <= 1.0 || h <= 1.0 {
        return;
    }

    let pal = theme.palette();
    let sx = w / NATIVE_WIDTH;
    let sy = h / NATIVE_HEIGHT;

    let map_pt = |x: f32, y: f32| point(bounds.origin.x + px(x * sx), bounds.origin.y + px(y * sy));
    let map_rect = |r: LogicalRect| Bounds {
        origin: map_pt(r.x, r.y),
        size: size(px(r.width * sx), px(r.height * sy)),
    };

    if let Some(board_img) = surface_assets.and_then(|a| a.board.as_ref()) {
        let _ = window.paint_image(
            bounds,
            bounds,
            Corners::all(px(4.0)),
            Arc::clone(board_img),
            0,
            false,
        );
    } else {
        // Lightweight palette fallback while async gallery decode completes on frame 0.
        window.paint_quad(quad(
            bounds,
            Corners::all(px(4.0)),
            rgb(pal.frame),
            px(0.0),
            Hsla::transparent_black(),
            BorderStyle::Solid,
        ));
        let field_bounds = map_rect(NATIVE_FIELD);
        window.paint_quad(quad(
            field_bounds,
            Corners::all(px(1.5)),
            rgb(pal.felt),
            px(0.0),
            Hsla::transparent_black(),
            BorderStyle::Solid,
        ));
        let bar_rect = LogicalRect::new(
            NATIVE_WIDTH / 2.0 - NATIVE_POINT_PITCH / 2.0,
            NATIVE_FIELD.y,
            NATIVE_POINT_PITCH,
            NATIVE_FIELD.height,
        );
        for r in [bar_rect, NATIVE_OFF_TRAY] {
            window.paint_quad(quad(
                map_rect(r),
                Corners::all(px(1.0)),
                rgb(pal.bar),
                px(0.0),
                Hsla::transparent_black(),
                BorderStyle::Solid,
            ));
        }
        for i in 0..12usize {
            let center = BoardGeometry::native_point_x(i);
            let left = center - NATIVE_POINT_PITCH / 2.0;
            let right = center + NATIVE_POINT_PITCH / 2.0;
            let top_color: Hsla = rgb(if i % 2 == 1 {
                pal.point_light
            } else {
                pal.point_dark
            })
            .into();
            let bot_color: Hsla = rgb(if i % 2 == 1 {
                pal.point_dark
            } else {
                pal.point_light
            })
            .into();
            paint_triangle(
                window,
                map_pt(left, NATIVE_FIELD.y),
                map_pt(right, NATIVE_FIELD.y),
                map_pt(center, 214.0),
                top_color,
            );
            paint_triangle(
                window,
                map_pt(left, NATIVE_FIELD.bottom()),
                map_pt(right, NATIVE_FIELD.bottom()),
                map_pt(center, 256.0),
                bot_color,
            );
        }
    }

    // Full preview position checkers on points, bars, and bear-off trays.
    let off = borne_off_counts(&GALLERY_PREVIEW_BOARD);
    let mut stacks: Vec<(i32, i32)> = POINT_COLUMNS
        .iter()
        .map(|pc| (pc.point, GALLERY_PREVIEW_BOARD[pc.point as usize]))
        .collect();
    stacks.push((0, GALLERY_PREVIEW_BOARD[0]));
    stacks.push((25, GALLERY_PREVIEW_BOARD[25]));
    if off[1] > 0 {
        stacks.push((26, -off[1]));
    }
    if off[0] > 0 {
        stacks.push((-1, off[0]));
    }

    let checker_pal = checker_theme.palette();
    for (pt, count) in stacks {
        if count == 0 {
            continue;
        }
        let stack = point_stack_geometry(pt, count, &BoardGeometry::BuiltIn);
        let white = count > 0;
        let is_bgblitz = checker_bgblitz.is_some();
        let sprite = if let Some(bg) = checker_bgblitz {
            Some(if white {
                &bg.thumbnail_white_checker
            } else {
                &bg.thumbnail_black_checker
            })
        } else {
            checker_assets.and_then(|a| {
                if white {
                    a.white_checker.as_ref()
                } else {
                    a.black_checker.as_ref()
                }
            })
        };
        for slot in stack.checker_rects() {
            let b = map_rect(slot);
            if let Some(img_sprite) = sprite {
                let draw_b = if is_bgblitz {
                    b
                } else {
                    scale_bounds_about_center(b, 1.0 / BUILTIN_CHECKER_BODY_FRAC)
                };
                let _ = window.paint_image(
                    draw_b,
                    draw_b,
                    Corners::default(),
                    Arc::clone(img_sprite),
                    0,
                    false,
                );
            } else {
                let fill_col: Hsla = rgb(if white {
                    checker_pal.white_checker
                } else {
                    checker_pal.black_checker
                })
                .into();
                let stroke_col: Hsla = if white {
                    rgb(0xb4b4a0).into()
                } else {
                    rgb(0x1c362b).into()
                };
                let radius = (b.size.height.min(b.size.width) / 2.0 - px(0.25)).max(px(1.0));
                paint_circle(
                    window,
                    b.center(),
                    radius,
                    fill_col,
                    Some((stroke_col, px(0.6))),
                );
            }
        }
    }

    // Centered left-rail doubling cube at exact built-in board coordinates.
    if let Some(cube_img) = cube_assets.and_then(|a| a.cube.as_ref()) {
        let cube_logical = cube_rect(&BoardGeometry::BuiltIn, None, None);
        let cb = scale_bounds_about_center(map_rect(cube_logical), 1.0 / BUILTIN_CUBE_BODY_FRAC);
        let _ = window.paint_image(cb, cb, Corners::default(), Arc::clone(cube_img), 0, false);
    }

    // Preview dice `[3, 2]` in exact built-in board coordinates.
    let dice = dice_placements(
        &BoardGeometry::BuiltIn,
        &[(0, Some(3)), (0, Some(2))],
        false,
        false,
    );
    for die in dice {
        let db = map_rect(die.rect);
        let die_sprite = dice_assets.and_then(|a| match die.value {
            Some(3) => a.white_dice_3.as_ref(),
            Some(2) => a.white_dice_2.as_ref(),
            _ => None,
        });
        if let Some(img_sprite) = die_sprite {
            let draw_b = scale_bounds_about_center(db, 1.0 / BUILTIN_DIE_BODY_FRAC);
            let _ = window.paint_image(
                draw_b,
                draw_b,
                Corners::default(),
                Arc::clone(img_sprite),
                0,
                false,
            );
        } else {
            paint_themed_die(
                window,
                db,
                dice_theme,
                true,
                die.value,
                DieUsage::Unused,
                1.0,
                false,
            );
        }
    }
}

/// Lightweight Settings → Board gallery thumbnail tile.
///
/// Renders either a fast BGBlitz composite (`~320×216` BGRA thumbnail + 2 corner
/// checkers at ~10% width) or a 1:1 miniature built-in board (`previewPosition`
/// with frame, inlay, surface texture, bar, bear-off tray, 24 points, checkers,
/// cube, and dice) with selection outline, badge, and theme name.
pub struct BoardGalleryTile {
    pub theme_id: String,
    pub label: SharedString,
    pub selected: bool,
    pub bgblitz_entry: Option<BgBlitzThemeEntry>,
    pub accent: Hsla,
    pub border: Hsla,
    pub surface_selected: Hsla,
}

impl BoardGalleryTile {
    pub fn render_element(self, id: impl Into<ElementId>) -> impl IntoElement {
        self.render_element_with_badge(id, None)
    }

    pub fn render_element_with_badge(
        self,
        id: impl Into<ElementId>,
        selected_badge: Option<(SharedString, Hsla)>,
    ) -> impl IntoElement {
        self.render_composite_with_badge(id, selected_badge, BoardGalleryOverrides::default())
    }

    pub fn render_composite_with_badge(
        self,
        id: impl Into<ElementId>,
        selected_badge: Option<(SharedString, Hsla)>,
        overrides: BoardGalleryOverrides,
    ) -> impl IntoElement {
        let mut thumb = if let Some(entry) = self.bgblitz_entry {
            let (white_checker, black_checker) = if let Some(c) = overrides.checker_bgblitz {
                (
                    img(c.thumbnail_white_checker)
                        .size_full()
                        .into_any_element(),
                    img(c.thumbnail_black_checker)
                        .size_full()
                        .into_any_element(),
                )
            } else if let Some(builtin) = overrides.checker_theme {
                let pal = builtin.palette();
                let assets = try_builtin_gallery_assets(builtin);
                let white_el = assets
                    .as_ref()
                    .and_then(|a| a.white_checker.clone())
                    .map(|sprite| img(sprite).size_full().into_any_element())
                    .unwrap_or_else(|| {
                        div()
                            .size_full()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(0xb4b4a0))
                            .bg(rgb(pal.white_checker))
                            .into_any_element()
                    });
                let black_el = assets
                    .as_ref()
                    .and_then(|a| a.black_checker.clone())
                    .map(|sprite| img(sprite).size_full().into_any_element())
                    .unwrap_or_else(|| {
                        div()
                            .size_full()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(0x1c362b))
                            .bg(rgb(pal.black_checker))
                            .into_any_element()
                    });
                (white_el, black_el)
            } else {
                (
                    img(entry.thumbnail_white_checker)
                        .size_full()
                        .into_any_element(),
                    img(entry.thumbnail_black_checker)
                        .size_full()
                        .into_any_element(),
                )
            };
            div()
                .relative()
                .w_full()
                .h(px(78.0))
                .rounded(px(4.0))
                .overflow_hidden()
                .child(img(entry.thumbnail_bg).size_full())
                .child(
                    div()
                        .absolute()
                        .bottom(px(6.0))
                        .left(px(14.0))
                        .w(px(13.0))
                        .h(px(13.0))
                        .child(white_checker),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(6.0))
                        .right(px(14.0))
                        .w(px(13.0))
                        .h(px(13.0))
                        .child(black_checker),
                )
        } else {
            let theme = BuiltInThemeId::parse(&self.theme_id).unwrap_or(BuiltInThemeId::Forest);
            let checker_theme = overrides.checker_theme.unwrap_or(theme);
            let cube_theme = overrides.cube_theme.unwrap_or(theme);
            let dice_theme = overrides.dice_theme.unwrap_or(theme);
            let checker_bgblitz = overrides.checker_bgblitz;
            div()
                .relative()
                .w_full()
                .h(px(78.0))
                .rounded(px(4.0))
                .overflow_hidden()
                .child(
                    canvas(
                        move |_, _, cx| {
                            let surface_assets = ensure_builtin_gallery_assets(theme, cx);
                            let checker_assets = if checker_theme == theme {
                                surface_assets.clone()
                            } else {
                                ensure_builtin_gallery_assets(checker_theme, cx)
                            };
                            let cube_assets = if cube_theme == theme {
                                surface_assets.clone()
                            } else if cube_theme == checker_theme {
                                checker_assets.clone()
                            } else {
                                ensure_builtin_gallery_assets(cube_theme, cx)
                            };
                            let dice_assets = if dice_theme == theme {
                                surface_assets.clone()
                            } else if dice_theme == checker_theme {
                                checker_assets.clone()
                            } else if dice_theme == cube_theme {
                                cube_assets.clone()
                            } else {
                                ensure_builtin_gallery_assets(dice_theme, cx)
                            };
                            (surface_assets, checker_assets, cube_assets, dice_assets)
                        },
                        move |bounds,
                              (surface_assets, checker_assets, cube_assets, dice_assets),
                              window,
                              _| {
                            paint_builtin_gallery_preview(
                                theme,
                                checker_theme,
                                dice_theme,
                                bounds,
                                surface_assets.as_ref(),
                                checker_assets.as_ref(),
                                checker_bgblitz.as_ref(),
                                cube_assets.as_ref(),
                                dice_assets.as_ref(),
                                window,
                            );
                        },
                    )
                    .size_full(),
                )
        };

        if self.selected
            && let Some((badge_text, badge_fg)) = selected_badge
        {
            thumb = thumb.child(
                div()
                    .absolute()
                    .top(px(4.0))
                    .left(px(4.0))
                    .px(px(5.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(self.accent)
                    .text_color(badge_fg)
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("✓ {badge_text}")),
            );
        }

        let mut card = div()
            .id(id)
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .p(px(7.0))
            .rounded(px(6.0));
        if self.selected {
            card = card
                .border_2()
                .border_color(self.accent)
                .bg(self.surface_selected);
        } else {
            card = card.border_1().border_color(self.border);
        }
        let mut label_el = div().text_xs().w_full().truncate().child(self.label);
        if self.selected {
            label_el = label_el.font_weight(FontWeight::SEMIBOLD);
        }
        card.child(thumb).child(label_el).test_support()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::{PlayFrame, checker_frame};
    use crate::geometry::{BearoffDirection, project_move};
    use gpui_kit::{AppContext, TestAppContext, WindowOptions, test::TestWindowExt};
    use std::sync::atomic::{AtomicI32, Ordering};

    #[gpui_kit::test]
    async fn board_view_renders_and_dispatches_click_to_move_and_dice_cube_events(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
        });

        let atlas = Arc::new(Mutex::new(ThemeAtlasCache::default()));
        let clicked_point = Arc::new(AtomicI32::new(-99));
        let dice_clicks = Arc::new(AtomicI32::new(0));
        let cube_clicks = Arc::new(AtomicI32::new(0));

        let cp = Arc::clone(&clicked_point);
        let dc = Arc::clone(&dice_clicks);
        let cc = Arc::clone(&cube_clicks);

        let (window, board_entity) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    let view = cx.new(|cx| {
                        let mut b = BoardView::new("test-board", Arc::clone(&atlas));
                        b.set_theme_config(
                            BoardThemeConfig {
                                board_theme: "terra-rossa".into(),
                                checker_theme: Some("ion".into()),
                                cube_theme: Some("slate".into()),
                                dice_theme: Some("match-board".into()),
                                ..Default::default()
                            },
                            cx,
                        );
                        b.set_play_orientation(
                            Some(PlayOrientation {
                                human: 0,
                                direction: BearoffDirection::Left,
                            }),
                            cx,
                        );
                        let pos = BoardPosition {
                            dice: vec![3, 1],
                            ..Default::default()
                        };
                        let preview = project_move(&pos.board, 0, &[3, 1], "8/5 6/5");
                        b.set_position(pos, cx);
                        b.set_preview(Some(preview), BoardViewMode::Arrows, cx);
                        b.set_interaction(
                            Some(BoardInteractionState {
                                checker_moves: BTreeMap::from([(6, 5), (8, 5), (13, 10)]),
                                checker_move_chains: BTreeMap::from([
                                    (6, vec![(6, 5)]),
                                    (8, vec![(8, 5), (5, 4)]),
                                    (13, vec![(13, 10), (10, 9)]),
                                ]),
                                hovered_source: Some(6),
                                dice: Some(BoardDiceInteraction {
                                    can_swap: true,
                                    used: [DieUsage::Half, DieUsage::Unused],
                                    ..Default::default()
                                }),
                                can_double: true,
                                cube_interactive: true,
                                ..Default::default()
                            }),
                            cx,
                        );
                        b
                    });

                    cx.subscribe(
                        &view,
                        move |_entity, event: &BoardEvent, _cx| match *event {
                            BoardEvent::PointClicked(pt) => {
                                cp.store(pt, Ordering::SeqCst);
                            }
                            BoardEvent::DiceClicked => {
                                dc.fetch_add(1, Ordering::SeqCst);
                            }
                            BoardEvent::CubeClicked => {
                                cc.fetch_add(1, Ordering::SeqCst);
                            }
                            BoardEvent::SourceHovered(_) | BoardEvent::RightClicked => {}
                        },
                    )
                    .detach();

                    view
                })
            })
            .expect("open test board window");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("test-board").visible());

            let hitboxes = board_entity.read(cx).last_hitboxes();
            assert_eq!(hitboxes.point_targets.len(), 28);
            assert!(hitboxes.dice_pair_bounds.is_some());
            assert!(hitboxes.cube_bounds.is_some());

            // Click point 6 via its prepaint screen-space hitbox center.
            let board_origin = window.find("test-board").bounds().origin;
            let p6_bounds = hitboxes
                .point_targets
                .iter()
                .find(|(pt, _)| *pt == 6)
                .unwrap()
                .1;
            let p6_local = p6_bounds.center() - board_origin;
            window.click_at("test-board", p6_local, cx);

            // Click dice pair center.
            let dice_local = hitboxes.dice_pair_bounds.unwrap().center() - board_origin;
            window.click_at("test-board", dice_local, cx);

            // Click cube center.
            let cube_local = hitboxes.cube_bounds.unwrap().center() - board_origin;
            window.click_at("test-board", cube_local, cx);
        })
        .expect("dispatch click events");

        // GPUI flushes Effect::Emit when update_window returns.
        assert_eq!(clicked_point.load(Ordering::SeqCst), 6);
        assert_eq!(dice_clicks.load(Ordering::SeqCst), 1);
        assert_eq!(cube_clicks.load(Ordering::SeqCst), 1);

        cx.update_window(window, |_, window, cx| {
            // Exercise checker flight animation frame rendering + cancellation.
            board_entity.update(cx, |view, cx| {
                let b = initial_board();
                view.enqueue_animation(
                    [PlayFrame::Checker(checker_frame(&b, 6, 3, 0, vec![3, 1]))],
                    cx,
                );
                assert!(view.is_animating());
            });
            window.render_frame(cx);
            board_entity.update(cx, |view, cx| {
                view.cancel_animation(cx);
                assert!(!view.is_animating());
            });
            window.render_frame(cx);
        })
        .expect("render and cancel animation");
    }

    #[gpui_kit::test]
    async fn keyboard_selects_a_localized_black_checker_step_and_swaps_dice(
        cx: &mut TestAppContext,
    ) {
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let (window, board) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    let board = cx.new(|cx| {
                        let mut board = BoardView::new(
                            "keyboard-test-board",
                            Arc::new(Mutex::new(ThemeAtlasCache::default())),
                        );
                        board.set_labels(
                            BoardLabels {
                                locale: neondojo_i18n::Locale::De,
                                ..Default::default()
                            },
                            cx,
                        );
                        let mut points = [0; 26];
                        points[0] = -1;
                        points[1] = -14;
                        points[24] = 15;
                        board.set_position(
                            BoardPosition {
                                board: points,
                                player: 1,
                                dice: vec![6, 4],
                                ..Default::default()
                            },
                            cx,
                        );
                        board.set_interaction(
                            Some(BoardInteractionState {
                                checker_moves: BTreeMap::from([(0, 6)]),
                                dice: Some(BoardDiceInteraction {
                                    can_swap: true,
                                    ..Default::default()
                                }),
                                ..Default::default()
                            }),
                            cx,
                        );
                        board
                    });
                    let seen = events.clone();
                    cx.subscribe(&board, move |_, ev: &BoardEvent, _| {
                        seen.borrow_mut().push(*ev)
                    })
                    .detach();
                    board
                })
            })
            .unwrap();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let figure = window.find("keyboard-test-board");
            assert_eq!(figure.role(), Some(gpui_kit::accesskit::Role::Figure));
            assert_eq!(figure.label(), Some("Backgammonbrett"));
            let summary = figure.description().expect("accessible board description");
            assert!(
                summary.contains("Schwarz am Wurf. Würfel 6, 4."),
                "{summary}"
            );
            assert!(summary.contains("24 × 14. Bar 1."), "{summary}");
            window.focus_next(cx);
            window.render_frame(cx);
            assert_eq!(window.find("board-move-chooser").focused(), Some(true));
            window.press("enter", cx);
            window.render_frame(cx);
            assert!(
                window
                    .within("popup-menu")
                    .find_by_label("Checker von Bar nach 19 ziehen")
                    .visible()
            );
            window.press("down", cx);
            window.press("enter", cx);
        })
        .unwrap();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            // Return to the menu and choose the second entry using the keyboard.
            window.press("enter", cx);
            window.render_frame(cx);
            window.press("down", cx);
            window.press("down", cx);
            window.press("enter", cx);
        })
        .unwrap();
        assert_eq!(
            *events.borrow(),
            [BoardEvent::PointClicked(0), BoardEvent::DiceClicked]
        );
        cx.update_window(window, |_, window, cx| {
            board.update(cx, |board, cx| board.set_interaction(None, cx));
            window.render_frame(cx);
            assert!(window.try_find("board-move-chooser").is_none());
            board.update(cx, |board, cx| board.set_cube_offer_pending(true, cx));
            window.render_frame(cx);
            let figure = window.find("keyboard-test-board");
            let summary = figure.description().unwrap();
            assert!(summary.contains("Doppel auf 2 angeboten"), "{summary}");
            assert!(!summary.contains("zentriert"), "{summary}");
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn board_gallery_tile_and_after_preview_and_bgblitz_eviction_render_cleanly(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
        });

        let repo_themes =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/themes");
        let atlas = Arc::new(Mutex::new(ThemeAtlasCache::new(Some(repo_themes), 1)));
        let bgblitz_entry = {
            let mut guard = atlas.lock().unwrap();
            let _ = guard.scan_bgblitz_dir();
            guard.bgblitz_entries().first().cloned().cloned()
        };

        struct GalleryHost {
            board: gpui_kit::Entity<BoardView>,
            entry: Option<BgBlitzThemeEntry>,
        }
        impl Render for GalleryHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let tile_builtin = BoardGalleryTile {
                    theme_id: "forest".into(),
                    label: "Forest".into(),
                    selected: true,
                    bgblitz_entry: None,
                    accent: rgb(0x315bc5).into(),
                    border: rgb(0xdce2ea).into(),
                    surface_selected: rgb(0xeaf0ff).into(),
                }
                .render_element("tile-forest");

                let tile_textured = BoardGalleryTile {
                    theme_id: "viridian".into(),
                    label: "Viridian".into(),
                    selected: false,
                    bgblitz_entry: None,
                    accent: rgb(0x315bc5).into(),
                    border: rgb(0xdce2ea).into(),
                    surface_selected: rgb(0xeaf0ff).into(),
                }
                .render_element("tile-viridian");

                let tile_composite = BoardGalleryTile {
                    theme_id: "walnut".into(),
                    label: "Custom Club".into(),
                    selected: true,
                    bgblitz_entry: None,
                    accent: rgb(0x315bc5).into(),
                    border: rgb(0xdce2ea).into(),
                    surface_selected: rgb(0xeaf0ff).into(),
                }
                .render_composite_with_badge(
                    "tile-custom-club",
                    Some(("Selected".into(), rgb(0xffffff).into())),
                    BoardGalleryOverrides {
                        checker_theme: Some(BuiltInThemeId::Ion),
                        checker_bgblitz: None,
                        cube_theme: Some(BuiltInThemeId::Slate),
                        dice_theme: Some(BuiltInThemeId::TerraRossa),
                    },
                );

                let mut row = div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .child(tile_builtin)
                    .child(tile_textured)
                    .child(tile_composite);
                if let Some(entry) = self.entry.clone() {
                    let tile_bgblitz = BoardGalleryTile {
                        theme_id: entry.id.clone(),
                        label: entry.name.clone().into(),
                        selected: false,
                        bgblitz_entry: Some(entry),
                        accent: rgb(0x315bc5).into(),
                        border: rgb(0xdce2ea).into(),
                        surface_selected: rgb(0xeaf0ff).into(),
                    }
                    .render_element("tile-bgblitz");
                    row = row.child(tile_bgblitz);
                }

                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .child(row)
                    .child(div().flex_1().child(self.board.clone()))
            }
        }

        let atlas_for_view = Arc::clone(&atlas);
        let first_bg_id = bgblitz_entry.as_ref().map(|e| e.id.clone());
        let (window, host) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    let board = cx.new(|cx| {
                        let mut b = BoardView::new("preview-board", Arc::clone(&atlas_for_view));
                        if let Some(id) = first_bg_id.clone() {
                            b.set_theme_config(
                                BoardThemeConfig {
                                    board_theme: id,
                                    ..Default::default()
                                },
                                cx,
                            );
                        }
                        let pos = BoardPosition {
                            dice: vec![3, 2],
                            ..Default::default()
                        };
                        let preview = project_move(&pos.board, 0, &[3, 2], "13/10 13/11");
                        b.set_position(pos, cx);
                        b.set_preview(Some(preview), BoardViewMode::After, cx);
                        b.set_cube_offer_pending(true, cx);
                        b.set_show_both_dice_colors(true, cx);
                        b
                    });
                    cx.new(|_| GalleryHost {
                        board,
                        entry: bgblitz_entry,
                    })
                })
            })
            .expect("open gallery host window");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("tile-forest").visible());
            assert!(window.find("tile-viridian").visible());
            assert!(window.find("preview-board").visible());

            // Verify After mode cleared dice hitboxes.
            let board_ent = host.read(cx).board.clone();
            assert!(
                board_ent
                    .read(cx)
                    .last_hitboxes()
                    .dice_pair_bounds
                    .is_none()
            );
        })
        .expect("update gallery host window");

        // Let the background BGBlitz decode commit via `insert_bgblitz_decoded`.
        cx.run_until_parked();

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let mut guard = atlas.lock().unwrap();
            let second_id = guard.bgblitz_entries().get(1).map(|e| e.id.clone());
            if let Some(second) = second_id {
                assert!(guard.get_or_load_bgblitz(&second).is_some());
                let dropped = guard.flush_evictions(Some(window), cx);
                assert!(
                    dropped > 0,
                    "LRU eviction must release GPU images via drop_image"
                );
            }
        })
        .expect("verify async BGBlitz decode and LRU eviction");
    }

    #[gpui_kit::test]
    async fn setters_skip_redundant_notifications_for_equal_values(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::sync::atomic::AtomicUsize;

        let atlas = Arc::new(Mutex::new(ThemeAtlasCache::default()));
        let notifications = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&notifications);

        let board = cx.update(|cx| {
            let entity = cx.new(|_| BoardView::new("guard-board", atlas));
            cx.observe(&entity, move |_, _| {
                counter.fetch_add(1, Ordering::SeqCst);
            })
            .detach();
            entity
        });

        cx.update(|cx| {
            board.update(cx, |b, cx| {
                // Setting defaults again must not emit any notification.
                b.set_position(BoardPosition::default(), cx);
                b.set_players("White", "Black", cx);
                b.set_labels(BoardLabels::default(), cx);
                b.set_theme_config(BoardThemeConfig::default(), cx);
                b.set_play_orientation(None, cx);
                b.set_preview(None, BoardViewMode::Before, cx);
                b.set_cube_offer_pending(false, cx);
                b.set_show_pip_counts(true, cx);
                b.set_show_player_bars(true, cx);
                b.set_show_both_dice_colors(false, cx);
                b.set_review_outline(None, cx);
                b.set_interaction(None, cx);
            });
        });
        assert_eq!(notifications.load(Ordering::SeqCst), 0);

        cx.update(|cx| {
            board.update(cx, |b, cx| {
                b.set_labels(
                    BoardLabels {
                        locale: neondojo_i18n::Locale::De,
                        pips: "Pips".into(),
                        off: "abgetragen".into(),
                        crawford: "Crawford".into(),
                    },
                    cx,
                );
            });
        });
        assert_eq!(notifications.load(Ordering::SeqCst), 1);
    }

    #[gpui_kit::test]
    async fn board_view_120_animation_frames_reuse_cached_shaped_lines_and_triangles(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
        });

        let atlas = Arc::new(Mutex::new(ThemeAtlasCache::default()));
        let (window, board_entity) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    cx.new(|cx| {
                        let mut b = BoardView::new("perf-board", Arc::clone(&atlas));
                        let pos = BoardPosition {
                            dice: vec![5, 3],
                            ..Default::default()
                        };
                        b.set_position(pos, cx);
                        let board = initial_board();
                        b.enqueue_animation(
                            [PlayFrame::Checker(checker_frame(
                                &board,
                                8,
                                3,
                                0,
                                vec![5, 3],
                            ))],
                            cx,
                        );
                        b
                    })
                })
            })
            .expect("open perf board window");

        // Frame 1 populates caches (24 live point numbers; 3D board WebP replaces
        // vector point triangles and baked cube faces replace live cube text).
        let after_frame_1 = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                board_entity.read(cx).paint_cache_stats()
            })
            .expect("render frame 1");

        assert_eq!(
            after_frame_1.triangle_builds, 0,
            "frame 1 should use the 3D board WebP instead of tessellating vector triangles"
        );
        assert!(
            after_frame_1.shape_line_calls >= 24,
            "frame 1 should shape the 24 live point numbers once"
        );

        // Frames 2..=120 must perform 0 additional CoreText shapes and 0 triangle tessellations.
        let after_frame_120 = cx
            .update_window(window, |_, window, cx| {
                for _ in 2..=120 {
                    board_entity.update(cx, |_, cx| cx.notify());
                    window.render_frame(cx);
                }
                board_entity.read(cx).paint_cache_stats()
            })
            .expect("render frames 2..=120");

        assert_eq!(
            after_frame_120.triangle_builds, after_frame_1.triangle_builds,
            "steady-state animation frames 2..=120 must do 0 triangle PathBuilder builds"
        );
        assert_eq!(
            after_frame_120.shape_line_calls, after_frame_1.shape_line_calls,
            "steady-state animation frames 2..=120 must do 0 CoreText shape_line calls"
        );
    }

    #[gpui_kit::test]
    async fn hover_move_preview_chains_and_demo_arrows_render_with_color_and_opacity(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
        });

        let atlas = Arc::new(Mutex::new(ThemeAtlasCache::default()));
        let (window, board_entity) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    cx.new(|cx| {
                        let mut b = BoardView::new("hover-arrows-board", Arc::clone(&atlas));
                        b.set_theme_config(
                            BoardThemeConfig {
                                move_preview_arrow_color: "blue".into(),
                                move_preview_arrow_opacity: 65,
                                ..Default::default()
                            },
                            cx,
                        );
                        b.set_position(
                            BoardPosition {
                                dice: vec![5, 3],
                                ..Default::default()
                            },
                            cx,
                        );
                        b.set_interaction(
                            Some(BoardInteractionState {
                                checker_moves: BTreeMap::from([(13, 8)]),
                                checker_move_chains: BTreeMap::from([(13, vec![(13, 8), (8, 5)])]),
                                hovered_source: Some(13),
                                ..Default::default()
                            }),
                            cx,
                        );
                        b
                    })
                })
            })
            .expect("open hover arrows board window");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("hover-arrows-board").visible());
            board_entity.update(cx, |b, cx| {
                b.set_interaction(None, cx);
                b.set_hover_preview_demo(
                    Some(vec![
                        MovePreviewStep {
                            from: 13,
                            to: 10,
                            die: 3,
                            hit: false,
                        },
                        MovePreviewStep {
                            from: 10,
                            to: 8,
                            die: 2,
                            hit: false,
                        },
                    ]),
                    cx,
                );
                b.set_theme_config(
                    BoardThemeConfig {
                        move_preview_arrow_color: "white".into(),
                        move_preview_arrow_opacity: 100,
                        ..Default::default()
                    },
                    cx,
                );
            });
            window.render_frame(cx);
        })
        .expect("render hover and demo arrows");
    }

    #[test]
    fn arrow_contour_never_protrudes_past_arrowhead_tip() {
        let scale = 1.5_f32;
        let cases = [
            // Normal curved move
            (
                point(px(60.0), px(120.0)),
                point(px(190.0), px(60.0)),
                point(px(320.0), px(120.0)),
                false,
            ),
            // Short 1-pip move
            (
                point(px(60.0), px(120.0)),
                point(px(82.0), px(90.0)),
                point(px(104.0), px(120.0)),
                false,
            ),
            // Chained continuation
            (
                point(px(200.0), px(200.0)),
                point(px(270.0), px(240.0)),
                point(px(350.0), px(210.0)),
                true,
            ),
            // Very short fallback
            (
                point(px(100.0), px(100.0)),
                point(px(106.0), px(95.0)),
                point(px(112.0), px(100.0)),
                false,
            ),
        ];

        for (p0, ctrl, p1, chained) in cases {
            for expand in [0.0_f32, 1.5 * scale, 3.0 * scale] {
                let pts = build_arrow_contour(p0, ctrl, p1, scale, expand, chained);
                assert!(pts.len() >= 3, "contour must form a closed polygon");
                assert!(
                    pts.iter()
                        .all(|p| f32::from(p.x).is_finite() && f32::from(p.y).is_finite()),
                    "all contour vertices must be finite"
                );
                // The arrowhead tip lies at `p1`; no vertex may extend past `p1`
                // along the tip's forward direction beyond `expand`.
                let dx = f32::from(p1.x) - f32::from(ctrl.x);
                let dy = f32::from(p1.y) - f32::from(ctrl.y);
                let len = dx.hypot(dy).max(1e-6);
                let ux = dx / len;
                let uy = dy / len;
                for pt in &pts {
                    let past_tip = (f32::from(pt.x) - f32::from(p1.x)) * ux
                        + (f32::from(pt.y) - f32::from(p1.y)) * uy;
                    assert!(
                        past_tip <= expand + 0.05,
                        "vertex protruded {past_tip} past tip (max allowed {expand})"
                    );
                }
            }
        }
    }
}
