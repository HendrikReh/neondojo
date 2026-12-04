//! Complete NeonDojo Settings & Profiles dialog (`SettingsDialog.tsx`).
//!
//! Hosts the categories (`General`, `Appearance`, `Analysis`, `Playing`,
//! `Board`, `Engines`, `AI provider`, `Profiles`) in a 164px vertical `TextNavBar` sidebar
//! with a sticky footer, 3-destination dirty tracking, `SettingsDraftGuardDialog`,
//! live `BackendFacade` async persistence via `TokioBridge`, and offline/test fallback.

pub mod analysis;
pub mod appearance;
pub mod board;
pub mod draft_guard;
pub mod engines;
pub mod general;
pub mod playing;
pub mod profiles;
pub(crate) mod provider;
#[cfg(test)]
mod tests;

use crate::app_context::DesktopAppContext;
use crate::i18n::{current_locale, format_domain_error, set_locale};
use crate::local_state::{LocalUiState, SavedBoardTheme};
use crate::settings::analysis::{
    ThresholdInputEntities, open_opening_book_dialog, render_analysis_section,
};
use crate::settings::appearance::render_appearance_section;
use crate::settings::board::{
    BoardSectionCallbacks, appearance_to_board_config, preview_arrow_demo_steps,
    preview_board_position, render_board_section,
};
use crate::settings::draft_guard::{
    GuardedDestination, SettingsCategory, SettingsDraft, config_locale_to_locale,
    config_mode_to_theme_mode, default_host_settings, default_profile_configuration,
    locale_to_config_locale, open_settings_draft_guard_dialog, palette_id_to_ui_theme,
    theme_mode_to_config_mode, ui_theme_to_palette_id,
};
use crate::settings::engines::{
    EngineSectionCallbacks, HostConcurrencyField, render_engines_section,
};
use crate::settings::general::render_general_section;
use crate::settings::playing::{PlaySectionCallbacks, render_playing_section};
use crate::settings::profiles::{ProfileSectionCallbacks, render_profiles_section};
use crate::theme::{NeonPaletteId, NeonTheme, NeonTypographyExt, ResolvedMode, ThemeMode};
use crate::tokio_bridge::TokioBridge;
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::decimal_input::{DecimalInput, DecimalInputConfig};
use crate::ui::engine_choices::{
    EnginePurpose, PlyStrength, analysis_engine, configuration_engine, engine_id,
    supported_depth_or_first,
};
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalBusyLock, ModalConfig, ModalSize, open_modal_dialog};
use crate::ui::text_nav::{TextNavBar, TextNavDensity, TextNavItem, TextNavOrientation};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt,
    Window,
    base::StyledExt,
    component::WindowExt,
    component::input::{InputEvent, InputState},
    component::slider::{SliderEvent, SliderState},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::api::MatchAnalysisEngine;
use neondojo::configuration::{
    ConfigurationDifference, ConfigurationDirection, ConfigurationPlay, ConfigurationProfile,
    RestoreConfiguration, UpdateConfiguration,
};
use neondojo::domain_error::ErrorKind;
use neondojo::facade::BackendFacade;
use neondojo::play::PlayMode;
use neondojo::player_directory::VirtualPlayerProfile;
use neondojo::profiles::{
    ActivateConfigurationProfile, CreateConfigurationProfile, DeleteConfigurationProfile,
    ProfileSourceAction, RenameConfigurationProfile, SaveConfigurationProfile,
};
use neondojo::settings::{EngineInfo, OpenSageInstallation, supports_top_two};
use neondojo_board::{
    BgBlitzThemeEntry, BgBlitzThemeScanWarning, BoardThemeConfig, BoardView, ThemeAtlasCache,
    discover_bgblitz_themes,
};
use neondojo_i18n::{I18n, Locale};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Confirmed play preferences used when opening New Match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedPlayDefaults {
    pub(crate) engine: MatchAnalysisEngine,
    pub(crate) strength: PlyStrength,
    pub revision: i64,
    pub human_player: i32,
    pub match_length: i32,
    pub mode: PlayMode,
    pub training_auto_analysis: bool,
}

impl Default for SavedPlayDefaults {
    fn default() -> Self {
        Self {
            engine: MatchAnalysisEngine::Gnubg,
            strength: PlyStrength::Ply(1),
            revision: 0,
            human_player: 0,
            match_length: 5,
            mode: PlayMode::Coach,
            training_auto_analysis: true,
        }
    }
}

impl SavedPlayDefaults {
    pub(crate) fn from_profile(play: &ConfigurationPlay, revision: i64) -> Self {
        let engine = analysis_engine(&play.engine);
        Self {
            engine,
            strength: if play.top_two && supports_top_two(engine_id(engine), play.plies) {
                PlyStrength::TopTwo
            } else {
                PlyStrength::Ply(play.plies)
            },
            revision,
            human_player: play.human_player.clamp(0, 1),
            match_length: play.match_length,
            mode: play.default_mode,
            training_auto_analysis: play.training_auto_analysis,
        }
    }
}

/// Payload emitted to `AppShell` whenever Settings successfully applies changes.
#[derive(Debug, Clone)]
pub struct AppliedSettingsEvent {
    pub locale: Locale,
    pub palette_id: NeonPaletteId,
    pub mode: ThemeMode,
    pub board_theme: String,
    pub board_config: BoardThemeConfig,
    pub play_defaults: SavedPlayDefaults,
    pub active_profile_name: SharedString,
    pub profile_modified: bool,
}

pub type OnSettingsApplied = Rc<dyn Fn(AppliedSettingsEvent, &mut Window, &mut App) + 'static>;

/// Step that failed during [`SettingsDialogView::apply_draft`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApplyDraftStep {
    ProfileConfiguration,
    HostSettings,
    OpenSage,
    MyPlayerProfile,
}

/// Partial-progress outcome of [`SettingsDialogView::apply_draft`].
///
/// Captures every destination that succeeded before a subsequent destination
/// failed so committed revisions and settings are rebased before surfacing the
/// error.
#[derive(Debug, Default)]
pub(crate) struct ApplyDraftOutcome {
    pub saved_cfg: Option<neondojo::configuration::ConfigurationState>,
    pub saved_host: Option<neondojo::settings::AppSettings>,
    pub saved_sage: Option<OpenSageInstallation>,
    pub saved_my: Option<neondojo::player_directory::MyPlayerProfile>,
    /// Host settings read again after the profile configuration was saved.
    pub latest_host: Option<neondojo::settings::AppSettings>,
    pub failed_step: Option<ApplyDraftStep>,
    pub error: Option<neondojo::domain_error::DomainError>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_apply_draft_steps<F1, Fut1, F5, Fut5, F2, Fut2, F3, Fut3, F4, Fut4>(
    update_cfg: Option<UpdateConfiguration>,
    host_payload: Option<neondojo::settings::AppSettings>,
    saved_host: neondojo::settings::AppSettings,
    sage_update: Option<(i64, String)>,
    my_profile_update: Option<Option<Uuid>>,
    save_cfg: F1,
    load_host: F5,
    save_host: F2,
    verify_sage: F3,
    set_my_profile: F4,
) -> ApplyDraftOutcome
where
    F1: FnOnce(UpdateConfiguration) -> Fut1,
    Fut1: std::future::Future<
            Output = Result<
                neondojo::configuration::ConfigurationState,
                neondojo::domain_error::DomainError,
            >,
        >,
    F5: FnOnce() -> Fut5,
    Fut5: std::future::Future<
            Output = Result<neondojo::settings::AppSettings, neondojo::domain_error::DomainError>,
        >,
    F2: FnOnce(neondojo::settings::AppSettings) -> Fut2,
    Fut2: std::future::Future<
            Output = Result<neondojo::settings::AppSettings, neondojo::domain_error::DomainError>,
        >,
    F3: FnOnce(i64, String) -> Fut3,
    Fut3: std::future::Future<
            Output = Result<OpenSageInstallation, neondojo::domain_error::DomainError>,
        >,
    F4: FnOnce(Option<Uuid>) -> Fut4,
    Fut4: std::future::Future<
            Output = Result<
                neondojo::player_directory::MyPlayerProfile,
                neondojo::domain_error::DomainError,
            >,
        >,
{
    let mut outcome = ApplyDraftOutcome::default();
    let mut host_payload = host_payload;
    if let Some(input) = update_cfg {
        match save_cfg(input).await {
            Ok(cfg) => outcome.saved_cfg = Some(cfg),
            Err(err) => {
                outcome.failed_step = Some(ApplyDraftStep::ProfileConfiguration);
                outcome.error = Some(err);
                return outcome;
            }
        }
        // The profile save copies play and analysis defaults into the host
        // settings and raises their version. Send the new version unless
        // another writer changed a host field since Settings loaded them.
        match load_host().await {
            Ok(latest) => {
                if let Some(payload) = host_payload.as_mut()
                    && draft_guard::same_host_fields(&latest, &saved_host)
                {
                    payload.version = latest.version;
                }
                outcome.latest_host = Some(latest);
            }
            Err(err) if host_payload.is_some() => {
                outcome.failed_step = Some(ApplyDraftStep::HostSettings);
                outcome.error = Some(err);
                return outcome;
            }
            Err(_) => {}
        }
    }
    if let Some(settings) = host_payload {
        match save_host(settings).await {
            Ok(host) => outcome.saved_host = Some(host),
            Err(err) => {
                outcome.failed_step = Some(ApplyDraftStep::HostSettings);
                outcome.error = Some(err);
                return outcome;
            }
        }
    }
    if let Some((version, path)) = sage_update {
        match verify_sage(version, path).await {
            Ok(inst) => outcome.saved_sage = Some(inst),
            Err(err) => {
                outcome.failed_step = Some(ApplyDraftStep::OpenSage);
                outcome.error = Some(err);
                return outcome;
            }
        }
    }
    if let Some(id) = my_profile_update {
        match set_my_profile(id).await {
            Ok(my) => outcome.saved_my = Some(my),
            Err(err) => {
                outcome.failed_step = Some(ApplyDraftStep::MyPlayerProfile);
                outcome.error = Some(err);
                return outcome;
            }
        }
    }
    outcome
}

/// Complete stateful GPUI Settings & Profiles modal view.
pub struct SettingsDialogView {
    facade: Option<BackendFacade>,
    persist_path: Option<PathBuf>,
    category: SettingsCategory,
    draft: SettingsDraft,
    engines: Vec<EngineInfo>,
    sage_installation: Option<OpenSageInstallation>,
    virtual_profiles: Vec<VirtualPlayerProfile>,
    profiles: Vec<ConfigurationProfile>,
    active_profile_id: Option<Uuid>,
    active_profile_name: SharedString,
    active_profile_revision: i64,
    profile_differences: Vec<ConfigurationDifference>,
    bgblitz_themes: Vec<BgBlitzThemeEntry>,
    bgblitz_scan_warnings: Vec<BgBlitzThemeScanWarning>,
    saved_board_themes: Vec<SavedBoardTheme>,

    gallery_scroll: gpui_kit::ScrollHandle,
    theme_file_status: Option<String>,
    changing_theme_files: bool,

    // Persistent GPUI inputs & board preview
    player_name_input: Entity<InputState>,
    gnubg_path_input: Entity<InputState>,
    sage_path_input: Entity<InputState>,
    profile_name_input: Entity<InputState>,
    provider: provider::ProviderInputs,
    threshold_inputs: ThresholdInputEntities,
    tutor_threshold_input: Entity<DecimalInput>,
    arrow_opacity_slider: Entity<SliderState>,
    preview_board: Entity<BoardView>,

    // Async status & conflict flags
    busy: ModalBusyLock,
    loading: bool,
    saving: bool,
    checking_gnubg: bool,
    verifying_sage: bool,
    save_error: Option<SharedString>,
    conflict: bool,
    gnubg_check_error: Option<SharedString>,
    sage_error: Option<SharedString>,
    profile_error: Option<SharedString>,
    profile_conflict: bool,

    on_applied: Option<OnSettingsApplied>,
    _subscriptions: Vec<Subscription>,
    _load_task: Option<Task<()>>,
    load_generation: u64,
    _gnubg_check_task: Option<Task<()>>,
    gnubg_check_generation: u64,
    _verify_sage_task: Option<Task<()>>,
    verify_sage_generation: u64,
}

/// A successful probe of the active GNUbg settings.
pub(crate) struct GnubgInstallationVerified;

impl EventEmitter<GnubgInstallationVerified> for SettingsDialogView {}

impl SettingsDialogView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        initial_category: SettingsCategory,
        facade: Option<BackendFacade>,
        persist_path: Option<PathBuf>,
        busy: ModalBusyLock,
        on_applied: Option<OnSettingsApplied>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = current_locale(cx);
        let sep = locale.decimal_separator();
        let active_theme = cx.try_global::<NeonTheme>().copied();
        let local_state = cx.try_global::<LocalUiState>().cloned().unwrap_or_default();
        let app_ctx = cx.try_global::<DesktopAppContext>().cloned();

        let palette_id = active_theme
            .map(|t| t.palette_id)
            .unwrap_or(local_state.appearance.theme);
        let mode = active_theme
            .map(|t| t.mode)
            .unwrap_or(local_state.appearance.mode);
        let gnubg_bin = app_ctx
            .as_ref()
            .map(|c| c.bootstrap.gnubg_binary.clone())
            .unwrap_or_else(|| "gnubg".into());

        let base_config = default_profile_configuration(locale, palette_id, mode, &local_state);
        let base_host = default_host_settings(&gnubg_bin);
        let draft = SettingsDraft::new(base_config.clone(), 1, base_host.clone(), None);

        let player_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(draft.draft_config.general.player_name.clone())
        });
        let gnubg_path_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(draft.draft_host.gnubg_path.clone())
        });
        let sage_path_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("/path/to/neongammon/venv/bin/python")
        });
        let profile_name_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(I18n::t(locale, "profile", "name")));

        let provider = provider::ProviderInputs::new(facade.as_ref(), window, cx);
        let this_weak = cx.weak_entity();
        let make_threshold_input = |id: &str,
                                    initial: String,
                                    field: &'static str,
                                    window: &mut Window,
                                    cx: &mut Context<Self>| {
            let weak = this_weak.clone();
            cx.new(|cx| {
                DecimalInput::new(
                    DecimalInputConfig::new(id, 0.005)
                        .min(0.001)
                        .max(1.0)
                        .separator(sep)
                        .width(104.0),
                    initial,
                    Some(Rc::new(move |value, _, cx| {
                        let val = value.to_string();
                        let _ = weak.update(cx, |this, cx| {
                            match field {
                                "questionable" => this.draft.thresholds.questionable = val,
                                "error" => this.draft.thresholds.error = val,
                                "blunder" => this.draft.thresholds.blunder = val,
                                "large_blunder" => this.draft.thresholds.large_blunder = val,
                                _ => {}
                            }
                            this.draft.sync_parsed_thresholds();
                            this.save_error = None;
                            cx.notify();
                        });
                    })),
                    window,
                    cx,
                )
            })
        };

        let threshold_inputs = ThresholdInputEntities {
            questionable: make_threshold_input(
                "settings-threshold-questionable",
                draft.thresholds.questionable.clone(),
                "questionable",
                window,
                cx,
            ),
            error: make_threshold_input(
                "settings-threshold-error",
                draft.thresholds.error.clone(),
                "error",
                window,
                cx,
            ),
            blunder: make_threshold_input(
                "settings-threshold-blunder",
                draft.thresholds.blunder.clone(),
                "blunder",
                window,
                cx,
            ),
            large_blunder: make_threshold_input(
                "settings-threshold-large-blunder",
                draft.thresholds.large_blunder.clone(),
                "large_blunder",
                window,
                cx,
            ),
        };

        let weak_tutor = this_weak.clone();
        let tutor_threshold_input = cx.new(|cx| {
            DecimalInput::new(
                DecimalInputConfig::new("settings-tutor-threshold", 0.005)
                    .min(0.0)
                    .max(1.0)
                    .separator(sep)
                    .width(104.0),
                draft.tutor_threshold_str.clone(),
                Some(Rc::new(move |value, _, cx| {
                    let val = value.to_string();
                    let _ = weak_tutor.update(cx, |this, cx| {
                        this.draft.tutor_threshold_str = val;
                        this.draft.sync_parsed_thresholds();
                        this.save_error = None;
                        cx.notify();
                    });
                })),
                window,
                cx,
            )
        });

        let atlas = app_ctx
            .as_ref()
            .map(|c| Arc::clone(&c.board_atlas))
            .unwrap_or_else(|| Arc::new(Mutex::new(ThemeAtlasCache::default())));
        let themes_dir = app_ctx
            .as_ref()
            .and_then(|c| c.bootstrap.custom_themes_dir.clone());
        let (mut bgblitz_themes, mut bgblitz_scan_warnings): (
            Vec<BgBlitzThemeEntry>,
            Vec<BgBlitzThemeScanWarning>,
        ) = atlas
            .lock()
            .ok()
            .map(|guard| {
                (
                    guard.bgblitz_entries().into_iter().cloned().collect(),
                    guard.bgblitz_scan_warnings().to_vec(),
                )
            })
            .unwrap_or_default();
        let needs_async_theme_scan =
            bgblitz_themes.is_empty() && bgblitz_scan_warnings.is_empty() && themes_dir.is_some();
        if needs_async_theme_scan
            && cx.try_global::<TokioBridge>().is_none()
            && let Some(dir) = themes_dir.as_deref()
            && let Ok(discovery) = discover_bgblitz_themes(dir)
        {
            if let Ok(mut guard) = atlas.lock() {
                guard.merge_bgblitz_entries(discovery.entries.clone());
                guard.set_bgblitz_scan_warnings(discovery.warnings.clone());
            }
            neondojo_board::BoardAtlasGeneration::bump(cx);
            bgblitz_themes = discovery.entries;
            bgblitz_scan_warnings = discovery.warnings;
        }

        let (min_opacity, max_opacity, _) =
            neondojo_rules::options::move_preview_arrow_opacity_bounds();
        let initial_arrow_opacity = draft
            .draft_config
            .appearance
            .move_preview_arrow_opacity
            .clamp(min_opacity, max_opacity);
        let arrow_opacity_slider = cx.new(|_| {
            SliderState::new()
                .min(min_opacity as f32)
                .max(max_opacity as f32)
                .step(5.0)
                .default_value(initial_arrow_opacity as f32)
        });

        let preview_board = cx.new(|cx| {
            let mut board = BoardView::new("settings-board-preview", Arc::clone(&atlas));
            crate::app_context::bind_localized_board_labels(&mut board, cx);
            board.set_theme_config(
                appearance_to_board_config(&draft.draft_config.appearance),
                cx,
            );
            board.set_position(preview_board_position(), cx);
            board.set_hover_preview_demo(Some(preview_arrow_demo_steps()), cx);
            board.set_players(
                I18n::t(locale, "settings", "light"),
                I18n::t(locale, "settings", "dark"),
                cx,
            );
            board.set_show_both_dice_colors(true, cx);
            board
        });

        if needs_async_theme_scan
            && let Some(dir) = themes_dir
            && cx.try_global::<TokioBridge>().is_some()
        {
            let atlas_for_scan = Arc::clone(&atlas);
            let task = TokioBridge::spawn_read(cx, async move {
                tokio::task::spawn_blocking(move || discover_bgblitz_themes(&dir).ok())
                    .await
                    .ok()
                    .flatten()
            });
            cx.spawn_in(window, async move |this, cx| {
                let Ok(Some(discovery)) = task.await else {
                    return;
                };
                if let Ok(mut guard) = atlas_for_scan.lock() {
                    guard.merge_bgblitz_entries(discovery.entries.clone());
                    guard.set_bgblitz_scan_warnings(discovery.warnings.clone());
                }
                let _ = this.update_in(cx, |view, _, cx| {
                    neondojo_board::BoardAtlasGeneration::bump(cx);
                    view.bgblitz_themes = atlas_for_scan
                        .lock()
                        .map(|atlas| atlas.bgblitz_entries().into_iter().cloned().collect())
                        .unwrap_or(discovery.entries);
                    view.bgblitz_scan_warnings = discovery.warnings;
                    let cfg = appearance_to_board_config(&view.draft.draft_config.appearance);
                    view.preview_board
                        .update(cx, |b, cx| b.set_theme_config(cfg, cx));
                    cx.notify();
                });
            })
            .detach();
        }

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe(
            &arrow_opacity_slider,
            |this, _state, event: &SliderEvent, cx| {
                let value = match *event {
                    SliderEvent::Change(val) | SliderEvent::Release(val) => val.end(),
                };
                let (min_opacity, max_opacity, _) =
                    neondojo_rules::options::move_preview_arrow_opacity_bounds();
                let pct = (value.round() as i32).clamp(min_opacity, max_opacity);
                if this
                    .draft
                    .draft_config
                    .appearance
                    .move_preview_arrow_opacity
                    != pct
                {
                    this.draft
                        .draft_config
                        .appearance
                        .move_preview_arrow_opacity = pct;
                    let cfg = appearance_to_board_config(&this.draft.draft_config.appearance);
                    this.preview_board
                        .update(cx, |b, cx| b.set_theme_config(cfg, cx));
                    this.save_error = None;
                    cx.notify();
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &player_name_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.draft.draft_config.general.player_name =
                        state.read(cx).value().to_string();
                    this.save_error = None;
                    cx.notify();
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &gnubg_path_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = state.read(cx).value().to_string();
                    if val != this.draft.draft_host.gnubg_path {
                        this.draft.draft_host.gnubg_path = val;
                        this.draft.gnubg_edited = true;
                        this.draft.gnubg_checked_version = None;
                        this.gnubg_check_error = None;
                        this.save_error = None;
                        cx.notify();
                    }
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &sage_path_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = state.read(cx).value().to_string();
                    if val != this.draft.draft_sage_path {
                        this.draft.draft_sage_path = val;
                        this.sage_error = None;
                        this.save_error = None;
                        cx.notify();
                    }
                }
            },
        ));

        let mut saved_board_themes = local_state.saved_board_themes.clone();
        saved_board_themes.sort_by(|a, b| {
            SavedBoardTheme::name_key(&a.name)
                .cmp(&SavedBoardTheme::name_key(&b.name))
                .then_with(|| a.id.cmp(&b.id))
        });

        let mut view = Self {
            facade,
            persist_path,
            category: initial_category,
            draft,
            engines: Vec::new(),
            sage_installation: None,
            virtual_profiles: Vec::new(),
            profiles: Vec::new(),
            active_profile_id: None,
            active_profile_name: SharedString::from("Standard"),
            active_profile_revision: 1,
            profile_differences: Vec::new(),
            bgblitz_themes,
            bgblitz_scan_warnings,
            saved_board_themes,
            gallery_scroll: gpui_kit::ScrollHandle::new(),
            theme_file_status: None,
            changing_theme_files: false,
            player_name_input,
            gnubg_path_input,
            sage_path_input,
            profile_name_input,
            provider,
            threshold_inputs,
            tutor_threshold_input,
            arrow_opacity_slider,
            preview_board,
            busy,
            loading: false,
            saving: false,
            checking_gnubg: false,
            verifying_sage: false,
            save_error: None,
            conflict: false,
            gnubg_check_error: None,
            sage_error: None,
            profile_error: None,
            profile_conflict: false,
            on_applied,
            _subscriptions: subscriptions,
            _load_task: None,
            load_generation: 0,
            _gnubg_check_task: None,
            gnubg_check_generation: 0,
            _verify_sage_task: None,
            verify_sage_generation: 0,
        };

        if view.facade.is_some() {
            view.load_from_backend(window, cx);
        }
        view
    }

    pub fn category(&self) -> SettingsCategory {
        self.category
    }

    pub fn draft(&self) -> &SettingsDraft {
        &self.draft
    }

    pub fn is_dirty(&self) -> bool {
        self.draft.is_dirty()
    }

    fn sync_inputs_from_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let player_name = self.draft.draft_config.general.player_name.clone();
        self.player_name_input
            .update(cx, |s, cx| s.set_value(player_name, window, cx));

        let gnubg_path = self.draft.draft_host.gnubg_path.clone();
        self.gnubg_path_input
            .update(cx, |s, cx| s.set_value(gnubg_path, window, cx));

        let sage_path = self.draft.draft_sage_path.clone();
        self.sage_path_input
            .update(cx, |s, cx| s.set_value(sage_path, window, cx));

        let q = self.draft.thresholds.questionable.clone();
        let e = self.draft.thresholds.error.clone();
        let b = self.draft.thresholds.blunder.clone();
        let lb = self.draft.thresholds.large_blunder.clone();
        let tutor = self.draft.tutor_threshold_str.clone();

        self.threshold_inputs
            .questionable
            .update(cx, |i, cx| i.set_canonical_value(&q, window, cx));
        self.threshold_inputs
            .error
            .update(cx, |i, cx| i.set_canonical_value(&e, window, cx));
        self.threshold_inputs
            .blunder
            .update(cx, |i, cx| i.set_canonical_value(&b, window, cx));
        self.threshold_inputs
            .large_blunder
            .update(cx, |i, cx| i.set_canonical_value(&lb, window, cx));
        self.tutor_threshold_input
            .update(cx, |i, cx| i.set_canonical_value(&tutor, window, cx));

        let (min_opacity, max_opacity, _) =
            neondojo_rules::options::move_preview_arrow_opacity_bounds();
        let opacity = self
            .draft
            .draft_config
            .appearance
            .move_preview_arrow_opacity
            .clamp(min_opacity, max_opacity) as f32;
        self.arrow_opacity_slider
            .update(cx, |s, cx| s.set_value(opacity, window, cx));

        let board_cfg = appearance_to_board_config(&self.draft.draft_config.appearance);
        self.preview_board
            .update(cx, |board, cx| board.set_theme_config(board_cfg, cx));
    }

    /// Loads configuration, host settings, engine catalog, NeonGammon installation,
    /// named profiles, and virtual player profiles in parallel via `TokioBridge`.
    pub fn load_from_backend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.load_generation = self.load_generation.wrapping_add(1);
        let generation = self.load_generation;
        self.loading = true;
        self.save_error = None;
        self.conflict = false;
        self.profile_conflict = false;
        cx.notify();

        let task = TokioBridge::spawn_read(cx, async move {
            let (cfg, settings, engines, sage, profiles, virtuals, my_profile) = tokio::join!(
                facade.get_configuration(),
                facade.get_settings(),
                facade.list_engines(),
                facade.get_open_sage(),
                facade.list_profiles(),
                facade.list_virtual_profiles(),
                facade.get_my_player_profile(),
            );
            (cfg, settings, engines, sage, profiles, virtuals, my_profile)
        });

        self.observe_load_from_backend(generation, task, window, cx);
    }

    #[allow(clippy::type_complexity)]
    fn observe_load_from_backend(
        &mut self,
        generation: u64,
        task: crate::tokio_bridge::ReadTask<(
            Result<
                neondojo::configuration::ConfigurationState,
                neondojo::domain_error::DomainError,
            >,
            Result<neondojo::settings::AppSettings, neondojo::domain_error::DomainError>,
            Result<Vec<EngineInfo>, neondojo::domain_error::DomainError>,
            Result<OpenSageInstallation, neondojo::domain_error::DomainError>,
            Result<Vec<ConfigurationProfile>, neondojo::domain_error::DomainError>,
            Result<
                neondojo::player_directory::VirtualPlayerList,
                neondojo::domain_error::DomainError,
            >,
            Result<
                neondojo::player_directory::MyPlayerProfile,
                neondojo::domain_error::DomainError,
            >,
        )>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                if view.load_generation != generation {
                    return;
                }
                view.loading = false;
                let Ok((cfg_res, host_res, eng_res, sage_res, prof_res, vp_res, my_res)) = result
                else {
                    cx.notify();
                    return;
                };
                if let Ok(engines) = eng_res {
                    view.engines = engines;
                }
                let loaded_sage_path = if let Ok(sage) = sage_res {
                    let path = sage.python_path.clone();
                    view.sage_installation = Some(sage);
                    Some(path)
                } else {
                    None
                };
                if let Ok(profs) = prof_res {
                    view.profiles = profs;
                }
                if let Ok(vps) = vp_res {
                    view.virtual_profiles = vps.items;
                }
                let my_id = my_res.ok().and_then(|m| m.profile.map(|p| p.id));

                match (cfg_res, host_res) {
                    (Ok(cfg_state), Ok(host_settings)) => {
                        view.active_profile_id = Some(cfg_state.active_profile.id);
                        view.active_profile_name =
                            SharedString::from(cfg_state.active_profile.name.clone());
                        view.active_profile_revision = cfg_state.active_profile.revision;
                        view.profile_differences = cfg_state.differences.clone();
                        view.draft = SettingsDraft::new(
                            cfg_state.current_configuration,
                            cfg_state.revision,
                            host_settings,
                            my_id,
                        );
                        if let Some(path) = loaded_sage_path {
                            view.draft.saved_sage_path = path.clone();
                            view.draft.draft_sage_path = path;
                        }
                        view.sync_inputs_from_draft(window, cx);
                    }
                    (Err(err), _) | (_, Err(err)) => {
                        if let Some(path) = loaded_sage_path {
                            view.draft.saved_sage_path = path.clone();
                            view.draft.draft_sage_path = path.clone();
                            view.sage_path_input.update(cx, |inp, cx| {
                                inp.set_value(path, window, cx);
                            });
                        }
                        let locale = current_locale(cx);
                        view.save_error = Some(format_domain_error(locale, &err).into());
                    }
                }
                cx.notify();
            });
        }));
    }

    /// Requests switching category or closing Settings; opens stacked
    /// `SettingsDraftGuardDialog` whenever unapplied edits exist across any of
    /// the 3 save destinations.
    pub fn request_destination(
        &mut self,
        destination: GuardedDestination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving || self.verifying_sage {
            return;
        }
        if !self.draft.is_dirty() {
            self.continue_to(destination, window, cx);
            return;
        }
        let locale = current_locale(cx);
        let hint = self
            .draft
            .dirty_destinations()
            .hint(locale)
            .map(SharedString::from);
        let can_apply = self.draft.can_apply(self.saving);
        let ent_discard = cx.entity();
        let ent_apply = cx.entity();

        open_settings_draft_guard_dialog(
            window,
            cx,
            self.busy.clone(),
            can_apply,
            hint,
            Rc::new(move |window, cx| {
                ent_discard.update(cx, |view, cx| {
                    view.draft.discard();
                    view.sync_inputs_from_draft(window, cx);
                    view.continue_to(destination, window, cx);
                });
            }),
            Rc::new(move |window, cx| {
                ent_apply.update(cx, |view, cx| {
                    view.apply_draft(Some(destination), window, cx);
                });
            }),
        );
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.draft.dirty_destinations().any()
    }

    pub fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request_destination(GuardedDestination::Close, window, cx);
    }

    fn continue_to(
        &mut self,
        destination: GuardedDestination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match destination {
            GuardedDestination::Close => {
                window.close_dialog(cx);
            }
            GuardedDestination::Profiles => {
                self.category = SettingsCategory::Profiles;
                cx.notify();
            }
            GuardedDestination::SwitchProfile(id) => self.activate_profile(id, window, cx),
            GuardedDestination::OpeningBook => open_opening_book_dialog(
                window,
                cx,
                self.facade.clone(),
                Some(&self.draft.draft_config.opening_book),
            ),
        }
    }

    /// Applies unapplied edits across whichever of the **3 save destinations**
    /// are dirty, then updates live theme, locale, local state, and shell menus.
    pub fn apply_draft(
        &mut self,
        continue_after: Option<GuardedDestination>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.draft.sync_parsed_thresholds();
        if !self.draft.can_apply(self.saving) {
            return;
        }
        let destinations = self.draft.dirty_destinations();

        if let Some(facade) = self.facade.clone() {
            self.saving = true;
            self.busy.set_busy_cx(true, cx);
            self.save_error = None;
            self.conflict = false;
            cx.notify();

            let update_cfg = destinations.profile_config.then(|| UpdateConfiguration {
                expected_revision: self.draft.config_revision,
                configuration: self.draft.draft_config.clone(),
            });
            let host_payload = destinations
                .host_engines
                .then(|| self.draft.host_settings_payload());
            let sage_update = (self.draft.draft_sage_path.trim()
                != self.draft.saved_sage_path.trim())
            .then(|| {
                let version = self
                    .sage_installation
                    .as_ref()
                    .map(|s| s.version)
                    .unwrap_or(1);
                (version, self.draft.draft_sage_path.clone())
            });
            let my_profile_update = destinations
                .my_player_profile
                .then_some(self.draft.draft_my_player_profile);
            let saved_host = self.draft.saved_host.clone();

            let task = TokioBridge::spawn_write(cx, async move {
                execute_apply_draft_steps(
                    update_cfg,
                    host_payload,
                    saved_host,
                    sage_update,
                    my_profile_update,
                    |input| facade.save_configuration(input),
                    || facade.get_settings(),
                    |settings| facade.save_settings(settings),
                    |version, path| facade.verify_open_sage(version, path),
                    |id| facade.set_my_player_profile(id),
                )
                .await
            });

            self.observe_apply_draft(task, continue_after, window, cx)
                .detach();
        } else {
            // Offline / headless test commit: rebase locally and apply live UI changes.
            self.draft.saved_config = self.draft.draft_config.clone();
            self.draft.saved_host = self.draft.draft_host.clone();
            self.draft.saved_sage_path = self.draft.draft_sage_path.clone();
            self.draft.saved_my_player_profile = self.draft.draft_my_player_profile;
            self.draft.gnubg_edited = false;
            self.commit_live_ui_effects(window, cx);
            if let Some(dest) = continue_after {
                self.continue_to(dest, window, cx);
            }
            cx.notify();
        }
    }

    /// Waits for the Apply task. Every outcome, including a failed Tokio task,
    /// clears the busy flag so the modal and ⌘Q are released.
    fn observe_apply_draft(
        &mut self,
        task: Task<Result<ApplyDraftOutcome, tokio::task::JoinError>>,
        continue_after: Option<GuardedDestination>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(outcome) => {
                    view.apply_draft_outcome(outcome, continue_after, window, cx);
                }
                Err(join_err) => {
                    view.saving = false;
                    view.busy.set_busy_cx(false, cx);
                    view.conflict = false;
                    view.save_error = Some(SharedString::from(join_err.to_string()));
                    cx.notify();
                }
            });
        })
    }

    pub(crate) fn apply_draft_outcome(
        &mut self,
        outcome: ApplyDraftOutcome,
        continue_after: Option<GuardedDestination>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        self.busy.set_busy_cx(false, cx);

        let committed_cfg = outcome.saved_cfg.is_some();
        if let Some(cfg_state) = outcome.saved_cfg {
            self.active_profile_id = Some(cfg_state.active_profile.id);
            self.active_profile_name = SharedString::from(cfg_state.active_profile.name);
            self.active_profile_revision = cfg_state.active_profile.revision;
            self.profile_differences = cfg_state.differences;
            self.draft
                .rebase_profile(cfg_state.current_configuration, cfg_state.revision);
        }
        if let Some(host) = outcome.saved_host {
            self.draft.saved_host = host.clone();
            self.draft.draft_host = host;
            self.draft.gnubg_edited = false;
            cx.emit(GnubgInstallationVerified);
        } else if let Some(latest) = outcome.latest_host {
            self.draft.rebase_host(latest);
        }
        if let Some(inst) = outcome.saved_sage {
            self.draft.saved_sage_path = inst.python_path.clone();
            self.draft.draft_sage_path = inst.python_path.clone();
            self.sage_installation = Some(inst);
        }
        if let Some(my) = outcome.saved_my {
            let id = my.profile.map(|p| p.id);
            self.draft.saved_my_player_profile = id;
            self.draft.draft_my_player_profile = id;
        }

        if committed_cfg || outcome.error.is_none() {
            self.commit_live_ui_effects(window, cx);
        }

        if let Some(err) = outcome.error {
            let locale = current_locale(cx);
            self.conflict = err.kind == ErrorKind::Conflict;
            self.save_error = Some(if self.conflict {
                I18n::t(locale, "settings", "conflict").into()
            } else {
                format_domain_error(locale, &err).into()
            });
        } else {
            self.save_error = None;
            self.conflict = false;
            if let Some(dest) = continue_after {
                self.continue_to(dest, window, cx);
            }
        }
        cx.notify();
    }

    fn commit_live_ui_effects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = config_locale_to_locale(&self.draft.saved_config.general.locale);
        let palette_id = ui_theme_to_palette_id(&self.draft.saved_config.appearance.ui_theme);
        let mode = config_mode_to_theme_mode(&self.draft.saved_config.appearance.mode);
        let board_theme = self.draft.saved_config.appearance.board_theme.clone();
        let system_dark = ResolvedMode::from_window_appearance(window.appearance()).is_dark();

        set_locale(locale, cx);
        NeonTheme::set(palette_id, mode, system_dark, cx);

        // Update DecimalInput decimal separators when language switched
        let sep = locale.decimal_separator();
        self.threshold_inputs
            .questionable
            .update(cx, |i, cx| i.set_separator(sep, window, cx));
        self.threshold_inputs
            .error
            .update(cx, |i, cx| i.set_separator(sep, window, cx));
        self.threshold_inputs
            .blunder
            .update(cx, |i, cx| i.set_separator(sep, window, cx));
        self.threshold_inputs
            .large_blunder
            .update(cx, |i, cx| i.set_separator(sep, window, cx));
        self.tutor_threshold_input
            .update(cx, |i, cx| i.set_separator(sep, window, cx));

        // Persist LocalUiState via the debounced background writer if configured
        if let Some(mut state) = cx.try_global::<LocalUiState>().cloned() {
            state.locale = locale.code().to_string();
            state.appearance.theme = palette_id;
            state.appearance.mode = mode;
            state.board_theme = board_theme.clone();
            state.move_preview_arrow_color = self
                .draft
                .saved_config
                .appearance
                .move_preview_arrow_color
                .clone();
            state.move_preview_arrow_opacity = self
                .draft
                .saved_config
                .appearance
                .move_preview_arrow_opacity;
            state.play_sounds = self.draft.saved_config.general.play_sounds;
            if let Some(path) = &self.persist_path {
                state.save_debounced(path);
            }
            cx.set_global(state);
        }

        if let Some(cb) = self.on_applied.clone() {
            let board_config = appearance_to_board_config(&self.draft.saved_config.appearance);
            cb(
                AppliedSettingsEvent {
                    locale,
                    palette_id,
                    mode,
                    board_theme,
                    board_config,
                    play_defaults: SavedPlayDefaults::from_profile(
                        &self.draft.saved_config.play,
                        self.draft.config_revision,
                    ),
                    active_profile_name: self.active_profile_name.clone(),
                    profile_modified: !self.profile_differences.is_empty(),
                },
                window,
                cx,
            );
        }
    }

    fn check_gnubg(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.gnubg_check_generation = self.gnubg_check_generation.wrapping_add(1);
        let generation = self.gnubg_check_generation;
        let path = self.draft.draft_host.gnubg_path.clone();
        let threads = self.draft.draft_host.gnubg_threads;
        self.checking_gnubg = true;
        self.draft.gnubg_checked_version = None;
        self.gnubg_check_error = None;
        cx.notify();

        let probe_path = path.clone();
        let task =
            TokioBridge::spawn_read(
                cx,
                async move { facade.check_gnubg(probe_path, threads).await },
            );
        self.observe_check_gnubg(generation, path, threads, task, window, cx);
    }

    fn observe_check_gnubg(
        &mut self,
        generation: u64,
        path: String,
        threads: Option<i32>,
        task: crate::tokio_bridge::ReadTask<
            Result<neondojo::settings::EngineCheckResponse, neondojo::domain_error::DomainError>,
        >,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._gnubg_check_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, _, cx| {
                if view.gnubg_check_generation != generation {
                    return;
                }
                view.checking_gnubg = false;
                let Ok(res) = result else {
                    cx.notify();
                    return;
                };
                if view.draft.draft_host.gnubg_path != path
                    || view.draft.draft_host.gnubg_threads != threads
                {
                    cx.notify();
                    return;
                }
                match res {
                    Ok(ok) => {
                        view.draft.gnubg_checked_version = Some(ok.version);
                        view.draft.gnubg_edited = false;
                        if view.draft.saved_host.gnubg_path == path
                            && view.draft.saved_host.gnubg_threads == threads
                        {
                            cx.emit(GnubgInstallationVerified);
                        }
                    }
                    Err(err) => {
                        let locale = current_locale(cx);
                        view.gnubg_check_error = Some(format_domain_error(locale, &err).into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn verify_sage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.verify_sage_generation = self.verify_sage_generation.wrapping_add(1);
        let generation = self.verify_sage_generation;
        let path = self.sage_path_input.read(cx).value().to_string();
        let version = self
            .sage_installation
            .as_ref()
            .map(|s| s.version)
            .unwrap_or(1);
        self.verifying_sage = true;
        self.busy.set_busy_cx(true, cx);
        self.sage_error = None;
        cx.notify();

        let task =
            TokioBridge::spawn_write(
                cx,
                async move { facade.verify_open_sage(version, path).await },
            );
        self.observe_verify_sage(generation, task, window, cx);
    }

    fn observe_verify_sage(
        &mut self,
        generation: u64,
        task: Task<
            Result<
                Result<OpenSageInstallation, neondojo::domain_error::DomainError>,
                tokio::task::JoinError,
            >,
        >,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._verify_sage_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, _, cx| {
                if view.verify_sage_generation != generation {
                    return;
                }
                view.verifying_sage = false;
                view.busy.set_busy_cx(false, cx);
                let res = match result {
                    Ok(res) => res,
                    Err(join_err) => {
                        view.sage_error = Some(SharedString::from(join_err.to_string()));
                        cx.notify();
                        return;
                    }
                };
                match res {
                    Ok(inst) => {
                        view.draft.saved_sage_path = inst.python_path.clone();
                        view.draft.draft_sage_path = inst.python_path.clone();
                        view.sage_installation = Some(inst);
                    }
                    Err(err) => {
                        let locale = current_locale(cx);
                        view.sage_error = Some(format_domain_error(locale, &err).into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn create_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.profile_name_input.read(cx).value().trim().to_string();
        if name.is_empty() || name.chars().count() > 80 {
            let locale = current_locale(cx);
            self.profile_error = Some(I18n::t(locale, "profile", "invalidName").into());
            cx.notify();
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let input = CreateConfigurationProfile {
            name,
            expected_state_revision: self.draft.config_revision,
            configuration: self.draft.draft_config.clone(),
        };
        self.run_profile_mutation(
            window,
            cx,
            async move { facade.create_profile(input).await },
        );
    }

    fn activate_profile(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let Some(target) = self.profiles.iter().find(|p| p.id == id) else {
            return;
        };
        let input = ActivateConfigurationProfile {
            expected_state_revision: self.draft.config_revision,
            expected_target_revision: target.revision,
            expected_source_revision: self.active_profile_revision,
            source_action: ProfileSourceAction::Keep,
            current_configuration: self.draft.saved_config.clone(),
        };
        if self.profile_differences.is_empty() {
            self.run_profile_mutation(window, cx, async move {
                facade.activate_profile(id, input).await
            });
            return;
        }

        let choice = profiles::confirm_profile_switch(&target.name, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(source_action) = choice.await else {
                return;
            };
            let _ = this.update_in(cx, |view, window, cx| {
                view.run_profile_mutation(window, cx, async move {
                    facade
                        .activate_profile(
                            id,
                            ActivateConfigurationProfile {
                                source_action,
                                ..input
                            },
                        )
                        .await
                });
            });
        })
        .detach();
    }

    fn overwrite_profile(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.profiles.iter().find(|p| p.id == id) else {
            return;
        };
        let locale = current_locale(cx);
        let message = I18n::format(
            locale,
            "profile",
            "overwriteMessage",
            &[("name", neondojo_i18n::Param::from(target.name.as_str()))],
        );
        let ent = cx.entity();
        profiles::open_profile_confirm_dialog(
            window,
            cx,
            self.busy.clone(),
            "overwriteTitle",
            message,
            "overwrite",
            Rc::new(move |window, cx| {
                ent.update(cx, |view, cx| {
                    view.overwrite_profile_confirmed(id, window, cx);
                });
            }),
        );
    }

    fn overwrite_profile_confirmed(
        &mut self,
        id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let Some(target) = self.profiles.iter().find(|p| p.id == id) else {
            return;
        };
        let input = SaveConfigurationProfile {
            expected_state_revision: self.draft.config_revision,
            expected_profile_revision: target.revision,
            configuration: self.draft.draft_config.clone(),
        };
        self.run_profile_mutation(window, cx, async move {
            facade.save_profile_snapshot(id, input).await
        });
    }

    fn rename_profile(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.profiles.iter().find(|p| p.id == id) else {
            return;
        };
        let current_name = target.name.clone();
        let ent = cx.entity();
        profiles::open_profile_rename_dialog(
            window,
            cx,
            self.busy.clone(),
            current_name,
            Rc::new(move |new_name, window, cx| {
                ent.update(cx, |view, cx| {
                    view.rename_profile_confirmed(id, new_name, window, cx);
                });
            }),
        );
    }

    fn rename_profile_confirmed(
        &mut self,
        id: Uuid,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let Some(target) = self.profiles.iter().find(|p| p.id == id) else {
            return;
        };
        let input = RenameConfigurationProfile {
            name,
            expected_state_revision: self.draft.config_revision,
            expected_profile_revision: target.revision,
        };
        self.run_profile_mutation(
            window,
            cx,
            async move { facade.update_profile(id, input).await },
        );
    }

    fn delete_profile(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.profiles.iter().find(|p| p.id == id) else {
            return;
        };
        let locale = current_locale(cx);
        let message = I18n::format(
            locale,
            "profile",
            "deleteMessage",
            &[("name", neondojo_i18n::Param::from(target.name.as_str()))],
        );
        let ent = cx.entity();
        profiles::open_profile_confirm_dialog(
            window,
            cx,
            self.busy.clone(),
            "deleteTitle",
            message,
            "delete",
            Rc::new(move |window, cx| {
                ent.update(cx, |view, cx| {
                    view.delete_profile_confirmed(id, window, cx);
                });
            }),
        );
    }

    fn delete_profile_confirmed(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let Some(target) = self.profiles.iter().find(|p| p.id == id) else {
            return;
        };
        let input = DeleteConfigurationProfile {
            expected_state_revision: self.draft.config_revision,
            expected_profile_revision: target.revision,
        };
        self.run_profile_mutation(
            window,
            cx,
            async move { facade.delete_profile(id, input).await },
        );
    }

    fn restore_active_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let message = I18n::format(
            locale,
            "profile",
            "discardMessage",
            &[(
                "name",
                neondojo_i18n::Param::from(self.active_profile_name.as_ref()),
            )],
        );
        let ent = cx.entity();
        profiles::open_profile_confirm_dialog(
            window,
            cx,
            self.busy.clone(),
            "discardTitle",
            message,
            "discard",
            Rc::new(move |window, cx| {
                ent.update(cx, |view, cx| {
                    view.restore_active_profile_confirmed(window, cx);
                });
            }),
        );
    }

    fn restore_active_profile_confirmed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let input = RestoreConfiguration {
            expected_state_revision: self.draft.config_revision,
            expected_profile_revision: self.active_profile_revision,
        };
        self.run_profile_mutation(window, cx, async move {
            facade.restore_configuration(input).await
        });
    }

    fn run_profile_mutation<F>(&mut self, window: &mut Window, cx: &mut Context<Self>, fut: F)
    where
        F: std::future::Future<
                Output = Result<
                    neondojo::configuration::ConfigurationState,
                    neondojo::domain_error::DomainError,
                >,
            > + Send
            + 'static,
    {
        self.saving = true;
        self.busy.set_busy_cx(true, cx);
        self.profile_error = None;
        self.profile_conflict = false;
        cx.notify();

        let facade = self.facade.clone();
        let task = TokioBridge::spawn_write(cx, async move {
            let state = fut.await?;
            // Profile changes copy play and analysis defaults into the host
            // settings and raise their version; read them again as well.
            let (list, host) = if let Some(f) = facade {
                let (list, host) = tokio::join!(f.list_profiles(), f.get_settings());
                (list.ok(), host.ok())
            } else {
                (None, None)
            };
            Ok::<_, neondojo::domain_error::DomainError>((state, list, host))
        });

        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.saving = false;
                view.busy.set_busy_cx(false, cx);
                let res = match result {
                    Ok(res) => res,
                    Err(join_err) => {
                        view.profile_error = Some(SharedString::from(join_err.to_string()));
                        cx.notify();
                        return;
                    }
                };
                match res {
                    Ok((cfg_state, maybe_list, maybe_host)) => {
                        view.active_profile_id = Some(cfg_state.active_profile.id);
                        view.active_profile_name =
                            SharedString::from(cfg_state.active_profile.name);
                        view.active_profile_revision = cfg_state.active_profile.revision;
                        view.profile_differences = cfg_state.differences;
                        if let Some(list) = maybe_list {
                            view.profiles = list;
                        }
                        view.draft
                            .rebase_profile(cfg_state.current_configuration, cfg_state.revision);
                        if let Some(host) = maybe_host {
                            view.draft.rebase_host(host);
                        }
                        view.sync_inputs_from_draft(window, cx);
                        view.commit_live_ui_effects(window, cx);
                    }
                    Err(err) => {
                        let locale = current_locale(cx);
                        view.profile_conflict = err.kind == ErrorKind::Conflict;
                        view.profile_error = Some(format_domain_error(locale, &err).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for SettingsDialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let system_dark = ResolvedMode::from_window_appearance(window.appearance()).is_dark();
        let pane_height = (f32::from(window.viewport_size().height) - 240.0).clamp(180.0, 620.0);
        let apply_label = I18n::t(locale, "profile", "apply");
        let disabled = self.saving || self.verifying_sage || self.provider.busy;
        let entity = cx.entity();

        let nav_items: Vec<TextNavItem> = SettingsCategory::ALL
            .iter()
            .map(|&cat| {
                TextNavItem::new(cat.id(), cat.label(locale))
                    .element_id(format!("settings-cat-{}", cat.id()))
                    .disabled(disabled)
            })
            .collect();

        let sidebar = div()
            .w(px(164.0))
            .flex_shrink_0()
            .pr(px(12.0))
            .border_r_1()
            .border_color(p.border)
            .child(
                TextNavBar::new("settings-category-nav", nav_items)
                    .active(Some(self.category.id()))
                    .orientation(TextNavOrientation::Vertical)
                    .density(TextNavDensity::Inline)
                    .palette(p)
                    .on_select({
                        let ent = entity.clone();
                        move |id, window, cx| {
                            if let Some(next) = SettingsCategory::from_id(id) {
                                ent.update(cx, |view, cx| {
                                    if next == SettingsCategory::Profiles {
                                        view.request_destination(
                                            GuardedDestination::Profiles,
                                            window,
                                            cx,
                                        );
                                    } else {
                                        view.category = next;
                                        cx.notify();
                                    }
                                });
                            }
                        }
                    }),
            );

        let content = match self.category {
            SettingsCategory::General => render_general_section(
                &self.draft,
                apply_label,
                &self.player_name_input,
                &self.virtual_profiles,
                disabled,
                p,
                Rc::new({
                    let ent = entity.clone();
                    move |lang, _, cx| {
                        ent.update(cx, |v, cx| {
                            v.draft.draft_config.general.locale = locale_to_config_locale(lang);
                            v.save_error = None;
                            cx.notify();
                        });
                    }
                }),
                Rc::new({
                    let ent = entity.clone();
                    move |id, _, cx| {
                        ent.update(cx, |v, cx| {
                            v.draft.draft_my_player_profile = id;
                            v.save_error = None;
                            cx.notify();
                        });
                    }
                }),
                cx,
            )
            .into_any_element(),

            SettingsCategory::Appearance => render_appearance_section(
                ui_theme_to_palette_id(&self.draft.draft_config.appearance.ui_theme),
                config_mode_to_theme_mode(&self.draft.draft_config.appearance.mode),
                system_dark,
                apply_label,
                disabled,
                p,
                Rc::new({
                    let ent = entity.clone();
                    move |pid, _, cx| {
                        ent.update(cx, |v, cx| {
                            v.draft.draft_config.appearance.ui_theme = palette_id_to_ui_theme(pid);
                            v.save_error = None;
                            cx.notify();
                        });
                    }
                }),
                Rc::new({
                    let ent = entity.clone();
                    move |mode, _, cx| {
                        ent.update(cx, |v, cx| {
                            v.draft.draft_config.appearance.mode = theme_mode_to_config_mode(mode);
                            v.save_error = None;
                            cx.notify();
                        });
                    }
                }),
                cx,
            )
            .into_any_element(),

            SettingsCategory::Analysis => render_analysis_section(
                &self.draft,
                &self.engines,
                &self.threshold_inputs,
                disabled,
                p,
                Rc::new({
                    let ent = entity.clone();
                    move |engine, _, cx| {
                        ent.update(cx, |v, cx| {
                            let depths =
                                EnginePurpose::Analysis.supported_depths(&v.engines, engine);
                            let defaults = &mut v.draft.draft_config.analysis;
                            if let Some(depth) = supported_depth_or_first(&depths, defaults.plies) {
                                defaults.engine = configuration_engine(engine);
                                defaults.plies = depth;
                                cx.notify();
                            }
                        });
                    }
                }),
                Rc::new({
                    let ent = entity.clone();
                    move |ply, _, cx| {
                        ent.update(cx, |v, cx| {
                            v.draft.draft_config.analysis.plies = ply;
                            cx.notify();
                        });
                    }
                }),
                Rc::new({
                    let ent = entity.clone();
                    move |scope, _, cx| {
                        ent.update(cx, |v, cx| {
                            v.draft.draft_config.analysis.scope = scope;
                            cx.notify();
                        });
                    }
                }),
                Rc::new({
                    let ent = entity.clone();
                    move |window, cx| {
                        ent.update(cx, |v, cx| {
                            v.request_destination(GuardedDestination::OpeningBook, window, cx);
                        });
                    }
                }),
                cx,
            )
            .into_any_element(),

            SettingsCategory::Play => render_playing_section(
                &self.draft,
                &self.engines,
                &self.tutor_threshold_input,
                disabled,
                p,
                PlaySectionCallbacks {
                    on_engine: Rc::new({
                        let ent = entity.clone();
                        move |engine, _, cx| {
                            ent.update(cx, |v, cx| {
                                let play = &mut v.draft.draft_config.play;
                                let selected = configuration_engine(engine);
                                if play.engine != selected
                                    && let Some(depth) = supported_depth_or_first(
                                        &EnginePurpose::Play.supported_depths(&v.engines, engine),
                                        play.plies,
                                    )
                                {
                                    play.engine = selected;
                                    play.plies = depth;
                                    play.top_two = false;
                                    cx.notify();
                                }
                            });
                        }
                    }),
                    on_strength: Rc::new({
                        let ent = entity.clone();
                        move |plies, top_two, _, cx| {
                            ent.update(cx, |v, cx| {
                                let play = &mut v.draft.draft_config.play;
                                play.plies = plies;
                                play.top_two = top_two;
                                cx.notify();
                            });
                        }
                    }),
                    on_mode: Rc::new({
                        let ent = entity.clone();
                        move |mode, _, cx| {
                            ent.update(cx, |v, cx| {
                                v.draft.draft_config.play.default_mode = mode;
                                cx.notify();
                            });
                        }
                    }),
                    on_auto_analysis: Rc::new({
                        let ent = entity.clone();
                        move |auto, _, cx| {
                            ent.update(cx, |v, cx| {
                                v.draft.draft_config.play.training_auto_analysis = auto;
                                cx.notify();
                            });
                        }
                    }),
                    on_human_player: Rc::new({
                        let ent = entity.clone();
                        move |human, _, cx| {
                            ent.update(cx, |v, cx| {
                                v.draft.draft_config.play.human_player = human;
                                cx.notify();
                            });
                        }
                    }),
                    on_match_length: Rc::new({
                        let ent = entity.clone();
                        move |len, _, cx| {
                            ent.update(cx, |v, cx| {
                                v.draft.draft_config.play.match_length = len;
                                cx.notify();
                            });
                        }
                    }),
                    on_sounds: Rc::new({
                        let ent = entity.clone();
                        move |sounds, _, cx| {
                            ent.update(cx, |v, cx| {
                                v.draft.draft_config.general.play_sounds = sounds;
                                cx.notify();
                            });
                        }
                    }),
                    on_direction: Rc::new({
                        let ent = entity.clone();
                        move |dir: ConfigurationDirection, _, cx| {
                            ent.update(cx, |v, cx| {
                                v.draft.draft_config.appearance.bearoff_direction = dir;
                                cx.notify();
                            });
                        }
                    }),
                },
                cx,
            )
            .into_any_element(),

            SettingsCategory::Board => render_board_section(
                &self.draft.draft_config.appearance,
                &self.preview_board,
                &self.arrow_opacity_slider,
                &self.saved_board_themes,
                &self.bgblitz_themes,
                &self.bgblitz_scan_warnings,
                disabled,
                p,
                BoardSectionCallbacks {
                    gallery_scroll: self.gallery_scroll.clone(),
                    theme_file_status: self.theme_file_status.clone(),
                    changing_theme_files: self.changing_theme_files,
                    on_import: Rc::new({
                        let ent = entity.clone();
                        move |_, cx| ent.update(cx, |view, cx| view.import_themes(cx))
                    }),
                    on_remove: Rc::new({
                        let ent = entity.clone();
                        move |id, window, cx| {
                            ent.update(cx, |view, cx| {
                                view.remove_theme(id, window, cx, board::trash_theme_zip)
                            })
                        }
                    }),
                    on_board_theme: Rc::new({
                        let ent = entity.clone();
                        move |theme, _, cx| {
                            ent.update(cx, |v, cx| {
                                v.draft.draft_config.appearance.board_theme = theme;
                                let cfg =
                                    appearance_to_board_config(&v.draft.draft_config.appearance);
                                v.preview_board
                                    .update(cx, |b, cx| b.set_theme_config(cfg, cx));
                                cx.notify();
                            });
                        }
                    }),
                    on_arrow_color: Rc::new({
                        let ent = entity.clone();
                        move |color, _, cx| {
                            ent.update(cx, |v, cx| {
                                v.draft.draft_config.appearance.move_preview_arrow_color = color;
                                let cfg =
                                    appearance_to_board_config(&v.draft.draft_config.appearance);
                                v.preview_board
                                    .update(cx, |b, cx| b.set_theme_config(cfg, cx));
                                v.save_error = None;
                                cx.notify();
                            });
                        }
                    }),
                    on_save_custom_theme: Rc::new({
                        let ent = entity.clone();
                        move |window, cx| {
                            ent.update(cx, |view, cx| view.open_save_board_theme(window, cx));
                        }
                    }),
                    on_select_saved_theme: Rc::new({
                        let ent = entity.clone();
                        move |id, _, cx| {
                            ent.update(cx, |view, cx| view.select_saved_board_theme(id, cx));
                        }
                    }),
                    on_update_saved_theme: Rc::new({
                        let ent = entity.clone();
                        move |id, window, cx| {
                            ent.update(cx, |view, cx| {
                                view.update_saved_board_theme(id, window, cx);
                            });
                        }
                    }),
                    on_rename_saved_theme: Rc::new({
                        let ent = entity.clone();
                        move |id, window, cx| {
                            ent.update(cx, |view, cx| {
                                view.rename_saved_board_theme(id, window, cx);
                            });
                        }
                    }),
                    on_delete_saved_theme: Rc::new({
                        let ent = entity.clone();
                        move |id, window, cx| {
                            ent.update(cx, |view, cx| {
                                view.delete_saved_board_theme(id, window, cx);
                            });
                        }
                    }),
                },
                window,
                cx,
            )
            .into_any_element(),

            SettingsCategory::Engines => render_engines_section(
                &self.draft,
                &self.gnubg_path_input,
                &self.sage_path_input,
                self.sage_installation.as_ref(),
                self.checking_gnubg,
                self.verifying_sage,
                self.gnubg_check_error.as_deref(),
                self.sage_error.as_deref(),
                disabled,
                p,
                EngineSectionCallbacks {
                    on_check_gnubg: Rc::new({
                        let ent = entity.clone();
                        move |window, cx| ent.update(cx, |v, cx| v.check_gnubg(window, cx))
                    }),
                    on_verify_sage: Rc::new({
                        let ent = entity.clone();
                        move |window, cx| ent.update(cx, |v, cx| v.verify_sage(window, cx))
                    }),
                    on_concurrency: Rc::new({
                        let ent = entity.clone();
                        move |field, value, _, cx| {
                            ent.update(cx, |v, cx| {
                                match field {
                                    HostConcurrencyField::GnubgAnalysis => {
                                        v.draft.draft_host.gnubg_threads = value;
                                    }
                                    HostConcurrencyField::GnubgPlay => {
                                        v.draft.draft_host.gnubg_play_threads = value;
                                    }
                                    HostConcurrencyField::SageAnalysis => {
                                        v.draft.draft_host.open_sage_threads = value;
                                    }
                                    HostConcurrencyField::SagePlay => {
                                        v.draft.draft_host.open_sage_play_threads = value;
                                    }
                                    HostConcurrencyField::ParallelJobs => {
                                        v.draft.draft_host.parallel_analysis_jobs = value;
                                    }
                                }
                                cx.notify();
                            });
                        }
                    }),
                },
                cx,
            )
            .into_any_element(),

            SettingsCategory::AiProvider => {
                self.provider_section(disabled, p, cx).into_any_element()
            }

            SettingsCategory::Profiles => render_profiles_section(
                &self.profiles,
                self.active_profile_id,
                &self.profile_differences,
                &self.profile_name_input,
                self.profile_conflict,
                self.profile_error.as_deref(),
                disabled,
                p,
                ProfileSectionCallbacks {
                    on_create: Rc::new({
                        let ent = entity.clone();
                        move |window, cx| ent.update(cx, |v, cx| v.create_profile(window, cx))
                    }),
                    on_activate: Rc::new({
                        let ent = entity.clone();
                        move |id, window, cx| {
                            ent.update(cx, |v, cx| {
                                v.request_destination(
                                    GuardedDestination::SwitchProfile(id),
                                    window,
                                    cx,
                                )
                            });
                        }
                    }),
                    on_overwrite: Rc::new({
                        let ent = entity.clone();
                        move |id, window, cx| {
                            ent.update(cx, |v, cx| v.overwrite_profile(id, window, cx));
                        }
                    }),
                    on_rename: Rc::new({
                        let ent = entity.clone();
                        move |id, window, cx| {
                            ent.update(cx, |v, cx| v.rename_profile(id, window, cx));
                        }
                    }),
                    on_delete: Rc::new({
                        let ent = entity.clone();
                        move |id, window, cx| {
                            ent.update(cx, |v, cx| v.delete_profile(id, window, cx));
                        }
                    }),
                    on_restore_all: Rc::new({
                        let ent = entity.clone();
                        move |window, cx| {
                            ent.update(cx, |v, cx| v.restore_active_profile(window, cx));
                        }
                    }),
                    on_reload_server: Rc::new({
                        let ent = entity.clone();
                        move |window, cx| {
                            ent.update(cx, |v, cx| v.load_from_backend(window, cx));
                        }
                    }),
                },
                cx,
            )
            .into_any_element(),
        };

        let destinations = self.draft.dirty_destinations();
        let dirty_hint = destinations.hint(locale);
        let can_apply = self.draft.can_apply(self.saving);

        div()
            .id("settings-modal-body")
            .test_support()
            .v_flex()
            .gap(px(14.0))
            .w_full()
            .child(
                div()
                    .h_flex()
                    .items_start()
                    .gap(px(18.0))
                    .h(px(pane_height))
                    .child(sidebar)
                    .child(
                        div()
                            .id("settings-content-scroll")
                            .v_flex()
                            .flex_1()
                            .min_w(px(0.0))
                            .max_h(px(pane_height))
                            .when(self.category == SettingsCategory::Board, |this| {
                                this.h(px(pane_height)).overflow_hidden()
                            })
                            .when(self.category != SettingsCategory::Board, |this| {
                                this.overflow_y_scroll().pr(px(4.0))
                            })
                            .when(self.loading, |this| {
                                this.child(
                                    div()
                                        .text_body()
                                        .text_color(p.muted)
                                        .child(I18n::t(locale, "settings", "loading")),
                                )
                            })
                            .when(!self.loading, |this| this.child(content)),
                    ),
            )
            .when_some(self.save_error.clone(), |this, err| {
                let ent_reload = entity.clone();
                let mut banner =
                    StatusBanner::new("settings-save-error", BannerKind::Error, err).palette(p);
                if self.conflict {
                    banner = banner.on_retry(
                        I18n::t(locale, "settings", "loadLatest"),
                        move |_, window, cx| {
                            ent_reload.update(cx, |v, cx| v.load_from_backend(window, cx));
                        },
                    );
                }
                this.child(banner)
            })
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .pt(px(12.0))
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .v_flex()
                            .gap(px(2.0))
                            .flex_1()
                            .min_w(px(0.0))
                            .when(destinations.any(), |this| {
                                this.child(
                                    div()
                                        .text_label()
                                        .text_color(p.accent)
                                        .child(I18n::t(locale, "settings", "unsaved")),
                                )
                            })
                            .when_some(dirty_hint, |this, hint| {
                                this.child(div().text_meta().text_color(p.muted).child(hint))
                            }),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                ActionButton::new("settings-modal-done")
                                    .icon(ActionIconName::Close)
                                    .label(I18n::t(locale, "settings", "done"))
                                    .disabled(disabled)
                                    .palette(p)
                                    .on_click({
                                        let ent = entity.clone();
                                        move |_, window, cx| {
                                            ent.update(cx, |v, cx| {
                                                v.request_destination(
                                                    GuardedDestination::Close,
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }
                                    }),
                            )
                            .when(
                                self.category != SettingsCategory::Profiles
                                    && (destinations.any() || self.saving),
                                |this| {
                                    let ent = entity.clone();
                                    this.child(
                                        ActionButton::new("settings-modal-apply")
                                            .icon(ActionIconName::Save)
                                            .label(if self.saving {
                                                I18n::t(locale, "settings", "saving")
                                            } else {
                                                apply_label
                                            })
                                            .primary()
                                            .disabled(!can_apply)
                                            .palette(p)
                                            .on_click(move |_, window, cx| {
                                                ent.update(cx, |v, cx| {
                                                    v.apply_draft(None, window, cx);
                                                });
                                            }),
                                    )
                                },
                            ),
                    ),
            )
    }
}

/// Opens the full Settings & Profiles dialog inside `WindowExt::open_dialog`,
/// returning the persistent [`Entity<SettingsDialogView>`] handle.
#[allow(clippy::too_many_arguments)]
pub fn open_settings_dialog(
    window: &mut Window,
    cx: &mut App,
    initial_category: SettingsCategory,
    facade: Option<BackendFacade>,
    persist_path: Option<PathBuf>,
    busy: ModalBusyLock,
    on_applied: Option<OnSettingsApplied>,
    on_close: Option<crate::ui::modal::ModalCloseCallback>,
) -> Entity<SettingsDialogView> {
    let view = cx.new(|cx| {
        SettingsDialogView::new(
            initial_category,
            facade,
            persist_path,
            busy.clone(),
            on_applied,
            window,
            cx,
        )
    });

    let win_w = f32::from(window.viewport_size().width);
    let modal_w = (win_w * 0.78)
        .clamp(880.0, 1280.0)
        .min((win_w - 48.0).max(640.0));
    let close_view = view.clone();
    let config = ModalConfig::new(crate::i18n::UiText::localized("settings", "title"))
        .subtitle(crate::i18n::UiText::localized("settings", "description"))
        .size(ModalSize::Custom(modal_w))
        .on_request_close(Rc::new(move |_, window, cx| {
            close_view.update(cx, |view, cx| {
                view.request_destination(GuardedDestination::Close, window, cx)
            });
        }))
        .busy_lock(busy);

    let view_for_body = view.clone();
    open_modal_dialog(
        window,
        cx,
        config,
        move |_, _| view_for_body.clone().into_any_element(),
        None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        on_close,
    );

    view
}
