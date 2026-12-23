//! Mandatory startup configuration profile picker (**Choose a profile**).
//!
//! Shown on every launch before the workspace becomes usable so the user can
//! confirm the last-used profile, switch to another saved profile, or create a
//! new named profile from NeonDojo's built-in defaults.

use crate::i18n::{UiText, current_locale};
use crate::keybindings::{CTX_TEXT_NAV, NavFirst, NavLast, NavNext, NavPrev, OpenAbout};
use crate::settings::profiles::confirm_profile_switch;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::TaskInterrupted;
use crate::tokio_bridge::TokioBridge;
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalBusyLock, ModalConfig, ModalSize, dialog_card, open_modal_dialog};
use gpui_kit::{
    App, AppContext, Context, CursorStyle, Entity, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Task, TestSupportExt, Window,
    accesskit::Role,
    base::StyledExt,
    component::{
        WindowExt,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::{
    configuration::{
        ConfigurationEngine, ConfigurationLocale, ConfigurationProfile, ConfigurationState,
    },
    domain_error::DomainError,
    facade::BackendFacade,
    profiles::{
        ActivateConfigurationProfile, CreateDefaultConfigurationProfile, ProfileSourceAction,
    },
};
use neondojo_i18n::{I18n, Locale, Param, format_ply};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use uuid::Uuid;

/// Async backend contract for [`StartupProfilePickerView`].
pub type StartupProfileFuture<T> =
    Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'static>>;

/// Abstracts profile loading, activation, and default-profile creation so the
/// startup picker can run against [`BackendFacade`] or deterministic test fakes.
pub trait StartupProfileService: Send + Sync + 'static {
    fn load(&self) -> StartupProfileFuture<(ConfigurationState, Vec<ConfigurationProfile>)>;

    fn activate(
        &self,
        id: Uuid,
        input: ActivateConfigurationProfile,
    ) -> StartupProfileFuture<ConfigurationState>;

    fn create_default(
        &self,
        input: CreateDefaultConfigurationProfile,
    ) -> StartupProfileFuture<ConfigurationState>;
}

/// Live [`StartupProfileService`] backed by [`BackendFacade`].
#[derive(Clone)]
pub struct FacadeStartupProfileService {
    facade: BackendFacade,
}

impl FacadeStartupProfileService {
    pub fn new(facade: BackendFacade) -> Self {
        Self { facade }
    }
}

impl StartupProfileService for FacadeStartupProfileService {
    fn load(&self) -> StartupProfileFuture<(ConfigurationState, Vec<ConfigurationProfile>)> {
        let facade = self.facade.clone();
        Box::pin(
            async move { tokio::try_join!(facade.get_configuration(), facade.list_profiles()) },
        )
    }

    fn activate(
        &self,
        id: Uuid,
        input: ActivateConfigurationProfile,
    ) -> StartupProfileFuture<ConfigurationState> {
        let facade = self.facade.clone();
        Box::pin(async move { facade.activate_profile(id, input).await })
    }

    fn create_default(
        &self,
        input: CreateDefaultConfigurationProfile,
    ) -> StartupProfileFuture<ConfigurationState> {
        let facade = self.facade.clone();
        Box::pin(async move { facade.create_default_profile(input).await })
    }
}

/// Callback invoked once a profile is active and ready to apply to the shell.
pub type StartupProfileCompleteCallback =
    Rc<dyn Fn(ConfigurationState, &mut Window, &mut App) + 'static>;

/// Callback invoked when the user chooses **Quit NeonDojo** from the picker.
pub type StartupProfileQuitCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Callback invoked when the user opens **About NeonDojo** over the picker.
pub type StartupProfileAboutCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Mode of the startup profile picker dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerMode {
    Loading,
    LoadFailed(SharedString),
    Pick,
    Create,
}

/// Validates a new profile name using the same length and control-character
/// rules as the backend (`1..=80` trimmed characters, no control characters).
pub(crate) fn validate_profile_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) || trimmed.chars().count() > 80 {
        return None;
    }
    Some(trimmed.to_string())
}

fn spawn_service_call<T: Send + Unpin + 'static>(
    is_write: bool,
    cx: &mut App,
    fut: StartupProfileFuture<T>,
) -> Task<Result<Result<T, DomainError>, TaskInterrupted>> {
    if cx.try_global::<TokioBridge>().is_some() {
        if is_write {
            TokioBridge::spawn_write(cx, fut)
        } else {
            let read = TokioBridge::spawn_read(cx, fut);
            cx.background_executor().spawn(read)
        }
    } else {
        cx.background_executor().spawn(async move { Ok(fut.await) })
    }
}

fn engine_display_name(engine: &ConfigurationEngine) -> &'static str {
    match engine {
        ConfigurationEngine::NeonGammonNative => "NeonGammon",
        ConfigurationEngine::Gnubg => "GNUbg",
        ConfigurationEngine::TachiAi => "TachiAI",
        ConfigurationEngine::TachiAiEnhanced => "TachiAI Enhanced",
        ConfigurationEngine::PureTd => "PureTD",
    }
}

fn profile_summary_meta(locale: Locale, profile: &ConfigurationProfile) -> String {
    let language = match profile.configuration.general.locale {
        ConfigurationLocale::De => Locale::De.display_name(),
        ConfigurationLocale::En => Locale::En.display_name(),
    };
    let engine = engine_display_name(&profile.configuration.analysis.engine);
    let depth = format_ply(
        locale,
        u32::try_from(profile.configuration.analysis.plies).unwrap_or(1),
    );
    format!("{language} · {engine} {depth}")
}

/// Interactive view hosted inside the mandatory startup **Choose a profile** modal.
pub struct StartupProfilePickerView {
    service: Arc<dyn StartupProfileService>,
    busy: ModalBusyLock,
    mode: PickerMode,
    config_state: Option<ConfigurationState>,
    profiles: Vec<ConfigurationProfile>,
    selected_profile_id: Option<Uuid>,
    working: bool,
    /// A Save or Discard question about the current profile is open.
    confirming_switch: bool,
    working_status_key: Option<&'static str>,
    action_error: Option<SharedString>,
    name_input: Entity<InputState>,
    name_validation_error: Option<SharedString>,
    row_focus_handles: Vec<(Uuid, FocusHandle)>,
    needs_focus_selected: bool,
    needs_focus_name_input: bool,
    load_error_focus: FocusHandle,
    on_complete: StartupProfileCompleteCallback,
    on_quit: StartupProfileQuitCallback,
    _task: Option<Task<()>>,
    _input_subscription: Subscription,
}

impl StartupProfilePickerView {
    pub fn new(
        service: Arc<dyn StartupProfileService>,
        busy: ModalBusyLock,
        on_complete: StartupProfileCompleteCallback,
        on_quit: StartupProfileQuitCallback,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = current_locale(cx);
        let name_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(I18n::t(locale, "profile", "name")));
        let input_subscription = cx.subscribe_in(
            &name_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if this.name_validation_error.is_some() || this.action_error.is_some() {
                        this.name_validation_error = None;
                        this.action_error = None;
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. }
                    if this.mode == PickerMode::Create && !this.working =>
                {
                    this.submit_create(window, cx);
                }
                _ => {}
            },
        );

        let mut view = Self {
            service,
            busy,
            mode: PickerMode::Loading,
            config_state: None,
            profiles: Vec::new(),
            selected_profile_id: None,
            working: false,
            confirming_switch: false,
            working_status_key: None,
            action_error: None,
            name_input,
            name_validation_error: None,
            row_focus_handles: Vec::new(),
            needs_focus_selected: false,
            needs_focus_name_input: false,
            load_error_focus: cx.focus_handle(),
            on_complete,
            on_quit,
            _task: None,
            _input_subscription: input_subscription,
        };
        view.load_profiles(window, cx);
        view
    }

    pub fn mode(&self) -> &PickerMode {
        &self.mode
    }

    pub fn selected_profile_id(&self) -> Option<Uuid> {
        self.selected_profile_id
    }

    pub fn is_working(&self) -> bool {
        self.working || matches!(self.mode, PickerMode::Loading)
    }

    /// Whether another dialog may open over the picker. Finishing a load or a
    /// profile change moves focus or closes the topmost dialog, which has to be
    /// the picker then.
    fn can_open_about(&self) -> bool {
        !self.is_working() && !self.confirming_switch
    }

    pub fn action_error(&self) -> Option<&str> {
        self.action_error.as_deref()
    }

    pub fn name_input(&self) -> &Entity<InputState> {
        &self.name_input
    }

    fn sync_row_focus_handles(&mut self, cx: &mut Context<Self>) {
        let existing = std::mem::take(&mut self.row_focus_handles);
        self.row_focus_handles = self
            .profiles
            .iter()
            .map(|profile| {
                let handle = existing
                    .iter()
                    .find(|(id, _)| *id == profile.id)
                    .map(|(_, h)| h.clone())
                    .unwrap_or_else(|| cx.focus_handle());
                (profile.id, handle)
            })
            .collect();
    }

    fn focus_handle_for(&self, id: Uuid) -> Option<&FocusHandle> {
        self.row_focus_handles
            .iter()
            .find(|(pid, _)| *pid == id)
            .map(|(_, handle)| handle)
    }

    /// Loads (or retries loading) the current configuration state and saved profiles.
    pub fn load_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = PickerMode::Loading;
        self.working = false;
        self.working_status_key = None;
        self.action_error = None;

        let service = Arc::clone(&self.service);
        let task = spawn_service_call(false, cx, service.load());
        self._task = Some(self.busy.run_task(
            task,
            window,
            cx,
            |view: &mut Self, result, window, cx| match result {
                Ok((cfg, profiles)) => {
                    let preselect = cfg.active_profile.id;
                    let selected = if profiles.iter().any(|p| p.id == preselect) {
                        Some(preselect)
                    } else {
                        profiles.first().map(|p| p.id)
                    };
                    view.config_state = Some(cfg);
                    view.profiles = profiles;
                    view.selected_profile_id = selected;
                    view.sync_row_focus_handles(cx);
                    view.mode = PickerMode::Pick;
                    view.action_error = None;
                    view.needs_focus_selected = true;
                }
                Err(failure) => {
                    let heading = I18n::t(current_locale(cx), "profile", "startupLoadFailed");
                    let msg = format!("{heading} {}", failure.message);
                    view.mode = PickerMode::LoadFailed(msg.trim_end().to_owned().into());
                    view.load_error_focus.focus(window, cx);
                }
            },
        ));
    }

    /// Refreshes `(config_state, profiles)` quietly after a revision conflict or
    /// missing profile error while preserving the user's visible error banner.
    fn refresh_snapshot_after_conflict(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let service = Arc::clone(&self.service);
        let task = spawn_service_call(false, cx, service.load());
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, _, cx| {
                if let Ok(Ok((cfg, profiles))) = result {
                    let keep_selection = view
                        .selected_profile_id
                        .filter(|id| profiles.iter().any(|p| p.id == *id))
                        .unwrap_or(cfg.active_profile.id);
                    view.config_state = Some(cfg);
                    view.profiles = profiles;
                    view.selected_profile_id = Some(keep_selection);
                    view.sync_row_focus_handles(cx);
                    cx.notify();
                }
            });
        }));
    }

    pub fn select_profile(
        &mut self,
        id: Uuid,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.working {
            return;
        }
        if self.profiles.iter().any(|p| p.id == id) {
            self.selected_profile_id = Some(id);
            self.action_error = None;
            if focus && let Some(handle) = self.focus_handle_for(id) {
                handle.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn select_by_index(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(profile) = self.profiles.get(index) {
            let id = profile.id;
            self.select_profile(id, true, window, cx);
        }
    }

    pub fn enter_create_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.working || self.mode != PickerMode::Pick {
            return;
        }
        let locale = current_locale(cx);
        self.name_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
            input.set_placeholder(I18n::t(locale, "profile", "name"), window, cx);
        });
        self.name_validation_error = None;
        self.action_error = None;
        self.mode = PickerMode::Create;
        self.needs_focus_name_input = true;
        cx.notify();
    }

    pub fn cancel_create_mode(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.working || self.mode != PickerMode::Create {
            return;
        }
        self.name_validation_error = None;
        self.action_error = None;
        self.mode = PickerMode::Pick;
        self.needs_focus_selected = true;
        cx.notify();
    }

    /// Handles the dialog's `on_request_close` (Escape).
    ///
    /// Escape never bypasses startup profile selection: in `Create` mode it
    /// returns to the picker; in all other modes it is ignored.
    pub fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == PickerMode::Create && !self.working {
            self.cancel_create_mode(window, cx);
        } else if self.mode == PickerMode::Pick
            && let Some(selected_id) = self.selected_profile_id
            && let Some(handle) = self.focus_handle_for(selected_id)
        {
            handle.focus(window, cx);
        }
    }

    /// Handles dialog Enter (`on_confirm`). Always returns `false` because
    /// completion is asynchronous and closes the dialog only after activation.
    pub fn handle_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.working {
            return false;
        }
        match self.mode {
            PickerMode::Pick => self.submit_continue(window, cx),
            PickerMode::Create => self.submit_create(window, cx),
            PickerMode::LoadFailed(_) => self.load_profiles(window, cx),
            PickerMode::Loading => {}
        }
        false
    }

    pub fn submit_continue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.working || self.mode != PickerMode::Pick {
            return;
        }
        let Some(cfg) = self.config_state.clone() else {
            return;
        };
        let Some(selected_id) = self.selected_profile_id else {
            return;
        };
        let Some(target) = self.profiles.iter().find(|p| p.id == selected_id).cloned() else {
            self.load_profiles(window, cx);
            return;
        };

        self.action_error = None;
        let switching_from_modified = selected_id != cfg.active_profile.id && cfg.dirty;
        if switching_from_modified {
            let choice = confirm_profile_switch(&target.name, window, cx);
            self.confirming_switch = true;
            cx.notify();
            self._task = Some(cx.spawn_in(window, async move |this, cx| {
                let choice = choice.await;
                let _ = this.update_in(cx, |view, window, cx| {
                    view.confirming_switch = false;
                    cx.notify();
                    let Some(source_action) = choice else {
                        return;
                    };
                    view.run_activate(selected_id, target.revision, source_action, window, cx);
                });
            }));
        } else {
            self.run_activate(
                selected_id,
                target.revision,
                ProfileSourceAction::Keep,
                window,
                cx,
            );
        }
    }

    fn run_activate(
        &mut self,
        id: Uuid,
        target_revision: i64,
        source_action: ProfileSourceAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cfg) = self.config_state.clone() else {
            return;
        };
        let input = ActivateConfigurationProfile {
            expected_state_revision: cfg.revision,
            expected_target_revision: target_revision,
            expected_source_revision: cfg.active_profile.revision,
            source_action,
            current_configuration: cfg.current_configuration,
        };
        let task = spawn_service_call(true, cx, self.service.activate(id, input));
        self.finish_with("startupActivating", task, window, cx);
    }

    /// Shows `status_key` while `task` changes the active profile, then closes the picker.
    fn finish_with(
        &mut self,
        status_key: &'static str,
        task: Task<Result<Result<ConfigurationState, DomainError>, TaskInterrupted>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.working = true;
        self.working_status_key = Some(status_key);
        self.action_error = None;
        self._task =
            Some(
                self.busy
                    .run_task(task, window, cx, |view: &mut Self, result, window, cx| {
                        view.working = false;
                        view.working_status_key = None;
                        match result {
                            Ok(active_state) => {
                                let on_complete = view.on_complete.clone();
                                window.close_dialog(cx);
                                on_complete(active_state, window, cx);
                            }
                            Err(failure) => {
                                view.action_error = Some(failure.message);
                                if failure.revision_conflict {
                                    view.refresh_snapshot_after_conflict(window, cx);
                                }
                            }
                        }
                    }),
            );
    }

    pub fn submit_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.working || self.mode != PickerMode::Create {
            return;
        }
        let raw_name = self.name_input.read(cx).value().to_string();
        let Some(name) = validate_profile_name(&raw_name) else {
            let locale = current_locale(cx);
            self.name_validation_error = Some(I18n::t(locale, "profile", "invalidName").into());
            cx.notify();
            return;
        };
        self.name_validation_error = None;
        self.action_error = None;

        let Some(cfg) = self.config_state.clone() else {
            return;
        };

        if cfg.dirty {
            let choice = confirm_profile_switch(&name, window, cx);
            self.confirming_switch = true;
            cx.notify();
            self._task = Some(cx.spawn_in(window, async move |this, cx| {
                let choice = choice.await;
                let _ = this.update_in(cx, |view, window, cx| {
                    view.confirming_switch = false;
                    cx.notify();
                    let Some(source_action) = choice else {
                        return;
                    };
                    view.run_create_default(name, source_action, window, cx);
                });
            }));
        } else {
            self.run_create_default(name, ProfileSourceAction::Keep, window, cx);
        }
    }

    fn run_create_default(
        &mut self,
        name: String,
        source_action: ProfileSourceAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cfg) = self.config_state.clone() else {
            return;
        };
        let input = CreateDefaultConfigurationProfile {
            name,
            expected_state_revision: cfg.revision,
            expected_source_revision: cfg.active_profile.revision,
            source_action,
            current_configuration: cfg.current_configuration,
        };
        let task = spawn_service_call(true, cx, self.service.create_default(input));
        self.finish_with("startupCreating", task, window, cx);
    }

    pub fn render_footer(&self, entity: Entity<Self>, cx: &App) -> gpui_kit::AnyElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let t = |key| I18n::t(locale, "profile", key);
        let disabled = self.working;
        let on_quit = self.on_quit.clone();

        let quit_button = ActionButton::new("startup-profile-quit")
            .label(t("startupQuit"))
            .variant(ActionButtonVariant::Ghost)
            .disabled(disabled)
            .palette(p)
            .on_click(move |_, window, cx| on_quit(window, cx));

        let right_actions = match &self.mode {
            PickerMode::Loading => div().h_flex().items_center().gap(px(8.0)).child(
                ActionButton::new("startup-profile-continue")
                    .label(t("startupContinue"))
                    .primary()
                    .disabled(true)
                    .palette(p),
            ),
            PickerMode::LoadFailed(_) => {
                let ent = entity.clone();
                div().h_flex().items_center().gap(px(8.0)).child(
                    ActionButton::new("startup-profile-retry")
                        .icon(ActionIconName::Refresh)
                        .label(t("retry"))
                        .primary()
                        .disabled(disabled)
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            ent.update(cx, |view, cx| view.load_profiles(window, cx));
                        }),
                )
            }
            PickerMode::Pick => {
                let ent_create = entity.clone();
                let ent_continue = entity.clone();
                let can_continue = !disabled && self.selected_profile_id.is_some();
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("startup-profile-create-open")
                            .icon(ActionIconName::Add)
                            .label(t("startupCreateOpen"))
                            .disabled(disabled)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_create
                                    .update(cx, |view, cx| view.enter_create_mode(window, cx));
                            }),
                    )
                    .child(
                        ActionButton::new("startup-profile-continue")
                            .label(t("startupContinue"))
                            .primary()
                            .disabled(!can_continue)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_continue
                                    .update(cx, |view, cx| view.submit_continue(window, cx));
                            }),
                    )
            }
            PickerMode::Create => {
                let ent_cancel = entity.clone();
                let ent_submit = entity;
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("startup-profile-create-cancel")
                            .label(t("cancel"))
                            .disabled(disabled)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_cancel
                                    .update(cx, |view, cx| view.cancel_create_mode(window, cx));
                            }),
                    )
                    .child(
                        ActionButton::new("startup-profile-create-submit")
                            .icon(ActionIconName::Add)
                            .label(t("startupCreateSubmit"))
                            .primary()
                            .disabled(disabled)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_submit.update(cx, |view, cx| view.submit_create(window, cx));
                            }),
                    )
            }
        };

        div()
            .h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(quit_button)
            .child(right_actions)
            .into_any_element()
    }

    fn render_profile_list(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_id = self.config_state.as_ref().map(|cfg| cfg.active_profile.id);
        let active_dirty = self.config_state.as_ref().is_some_and(|cfg| cfg.dirty);
        let count = self.profiles.len();
        let disabled = self.working;
        let entity = cx.entity();

        let mut list = div()
            .id("startup-profile-list")
            .test_support()
            .role(Role::Group)
            .aria_label(I18n::t(locale, "profile", "profiles"))
            .v_flex()
            .gap(px(8.0))
            .max_h(px(300.0))
            .overflow_y_scroll();

        for (index, profile) in self.profiles.iter().enumerate() {
            let id = profile.id;
            let is_selected = self.selected_profile_id == Some(id);
            let is_last_used = active_id == Some(id);
            let is_modified = is_last_used && active_dirty;
            let meta = profile_summary_meta(locale, profile);
            let row_focus = self
                .focus_handle_for(id)
                .cloned()
                .unwrap_or_else(|| cx.focus_handle());

            let mut aria_parts = vec![profile.name.clone()];
            if is_last_used {
                aria_parts.push(I18n::t(locale, "profile", "startupLastUsed").to_string());
            }
            if is_modified {
                aria_parts.push(I18n::t(locale, "profile", "modified").to_string());
            }
            let aria_label = aria_parts.join(", ");

            let ent_click = entity.clone();
            let ent_prev = entity.clone();
            let ent_next = entity.clone();
            let ent_first = entity.clone();
            let ent_last = entity.clone();
            let ent_space = entity.clone();

            let radio_dot = div()
                .w(px(16.0))
                .h(px(16.0))
                .rounded_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(if is_selected {
                    p.accent
                } else {
                    p.control_border
                })
                .bg(if is_selected { p.accent } else { p.surface })
                .when(is_selected, |el| {
                    el.child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(p.accent_text))
                });

            let row = div()
                .id(SharedString::from(format!("startup-profile-option-{id}")))
                .test_support()
                .track_focus(&row_focus.tab_stop(is_selected && !disabled))
                .role(Role::RadioButton)
                .aria_label(aria_label)
                .aria_toggled(is_selected.into())
                .aria_selected(is_selected)
                .key_context(CTX_TEXT_NAV)
                .h_flex()
                .items_center()
                .gap(px(12.0))
                .p(px(12.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(if is_selected { p.accent } else { p.border })
                .bg(if is_selected {
                    p.selected
                } else {
                    p.surface_alt
                })
                .when(disabled, |el| el.opacity(0.6).cursor(CursorStyle::Arrow))
                .when(!disabled, |el| {
                    el.cursor_pointer()
                        .hover(move |s| {
                            if is_selected {
                                s.bg(p.selected).border_color(p.accent)
                            } else {
                                s.bg(p.surface).border_color(p.accent)
                            }
                        })
                        .on_click(move |_, window, cx| {
                            ent_click.update(cx, |view, cx| {
                                view.select_profile(id, true, window, cx);
                            });
                        })
                        .on_action(move |_: &NavPrev, window, cx| {
                            if count > 0 {
                                let target = (index + count - 1) % count;
                                ent_prev.update(cx, |view, cx| {
                                    view.select_by_index(target, window, cx);
                                });
                            }
                        })
                        .on_action(move |_: &NavNext, window, cx| {
                            if count > 0 {
                                let target = (index + 1) % count;
                                ent_next.update(cx, |view, cx| {
                                    view.select_by_index(target, window, cx);
                                });
                            }
                        })
                        .on_action(move |_: &NavFirst, window, cx| {
                            ent_first.update(cx, |view, cx| view.select_by_index(0, window, cx));
                        })
                        .on_action(move |_: &NavLast, window, cx| {
                            if count > 0 {
                                ent_last.update(cx, |view, cx| {
                                    view.select_by_index(count - 1, window, cx);
                                });
                            }
                        })
                        .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                            if ev.keystroke.key == "space" {
                                ent_space.update(cx, |view, cx| {
                                    view.select_profile(id, true, window, cx);
                                });
                                cx.stop_propagation();
                            }
                        })
                })
                .child(radio_dot)
                .child(
                    div()
                        .v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(3.0))
                        .child(
                            div()
                                .h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_panel()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text)
                                        .child(profile.name.clone()),
                                )
                                .when(is_last_used, |el| {
                                    el.child(
                                        div()
                                            .text_micro()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(p.accent)
                                            .text_color(p.accent_text)
                                            .child(I18n::t(locale, "profile", "startupLastUsed")),
                                    )
                                })
                                .when(is_modified, |el| {
                                    el.child(
                                        div()
                                            .text_micro()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(p.warning_bg)
                                            .border_1()
                                            .border_color(p.warning_border)
                                            .text_color(p.warning_text)
                                            .child(I18n::t(locale, "profile", "modified")),
                                    )
                                }),
                        )
                        .child(div().text_meta().text_color(p.muted).child(meta)),
                );

            list = list.child(row);
        }

        list
    }
}

impl Render for StartupProfilePickerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.needs_focus_selected && self.mode == PickerMode::Pick {
            self.needs_focus_selected = false;
            if let Some(selected_id) = self.selected_profile_id
                && let Some(handle) = self.focus_handle_for(selected_id)
            {
                handle.focus(window, cx);
            }
        }
        if self.needs_focus_name_input && self.mode == PickerMode::Create {
            self.needs_focus_name_input = false;
            self.name_input
                .update(cx, |input, cx| input.focus(window, cx));
        }

        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let t = |key| I18n::t(locale, "profile", key);

        match &self.mode {
            PickerMode::Loading => div()
                .id("startup-profile-loading")
                .test_support()
                .v_flex()
                .gap(px(12.0))
                .child(
                    dialog_card(p).child(div().text_body().text_color(p.muted).child(t("loading"))),
                )
                .into_any_element(),

            PickerMode::LoadFailed(message) => div()
                .id("startup-profile-load-error")
                .test_support()
                .track_focus(&self.load_error_focus)
                .v_flex()
                .gap(px(12.0))
                .child(
                    StatusBanner::new(
                        "startup-profile-error-banner",
                        BannerKind::Error,
                        message.clone(),
                    )
                    .palette(p),
                )
                .into_any_element(),

            PickerMode::Pick => {
                let modified_hint = self.config_state.as_ref().and_then(|cfg| {
                    (cfg.dirty && self.selected_profile_id == Some(cfg.active_profile.id)).then(
                        || {
                            I18n::format(
                                locale,
                                "profile",
                                "startupModifiedHint",
                                &[("name", Param::from(cfg.active_profile.name.as_str()))],
                            )
                        },
                    )
                });
                let action_error = self.action_error.clone();
                let working_label = self.working_status_key.map(t);
                let entity_for_retry = cx.entity();

                div()
                    .id("startup-profile-picker-body")
                    .test_support()
                    .v_flex()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_body()
                            .text_color(p.muted)
                            .child(t("startupDescription")),
                    )
                    .when_some(action_error, |el, message| {
                        let ent = entity_for_retry.clone();
                        el.child(
                            StatusBanner::new(
                                "startup-profile-error-banner",
                                BannerKind::Error,
                                message,
                            )
                            .palette(p)
                            .on_retry(
                                t("retry"),
                                move |_, window, cx| {
                                    ent.update(cx, |view, cx| view.submit_continue(window, cx));
                                },
                            ),
                        )
                    })
                    .child(self.render_profile_list(p, locale, cx))
                    .when_some(modified_hint, |el, hint| {
                        el.child(div().text_meta().text_color(p.muted).child(hint))
                    })
                    .when_some(working_label, |el, status| {
                        el.child(
                            StatusBanner::new("startup-profile-status", BannerKind::Info, status)
                                .palette(p),
                        )
                    })
                    .into_any_element()
            }

            PickerMode::Create => {
                let char_count = self.name_input.read(cx).value().chars().count();
                let validation_err = self.name_validation_error.clone();
                let action_err = self.action_error.clone();
                let working_label = self.working_status_key.map(t);
                let entity_for_retry = cx.entity();

                div()
                    .id("startup-profile-create-body")
                    .test_support()
                    .v_flex()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_panel()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(t("startupCreateTitle")),
                    )
                    .child(
                        div()
                            .text_body()
                            .text_color(p.muted)
                            .child(t("startupCreateHint")),
                    )
                    .when_some(action_err, |el, message| {
                        let ent = entity_for_retry.clone();
                        el.child(
                            StatusBanner::new(
                                "startup-profile-error-banner",
                                BannerKind::Error,
                                message,
                            )
                            .palette(p)
                            .on_retry(
                                t("retry"),
                                move |_, window, cx| {
                                    ent.update(cx, |view, cx| view.submit_create(window, cx));
                                },
                            ),
                        )
                    })
                    .child(
                        div()
                            .v_flex()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .justify_between()
                                    .child(div().text_label().text_color(p.muted).child(t("name")))
                                    .child(
                                        div()
                                            .text_micro()
                                            .tabular_nums()
                                            .text_color(if char_count > 80 {
                                                p.danger_text
                                            } else {
                                                p.muted
                                            })
                                            .child(format!("{char_count} / 80")),
                                    ),
                            )
                            .child(
                                Input::new(&self.name_input)
                                    .id("startup-profile-name-input")
                                    .disabled(self.working),
                            ),
                    )
                    .when_some(validation_err, |el, message| {
                        el.child(
                            div()
                                .id("startup-profile-name-error")
                                .test_support()
                                .text_meta()
                                .text_color(p.danger_text)
                                .child(message),
                        )
                    })
                    .when_some(working_label, |el, status| {
                        el.child(
                            StatusBanner::new("startup-profile-status", BannerKind::Info, status)
                                .palette(p),
                        )
                    })
                    .into_any_element()
            }
        }
    }
}

/// Handles **About NeonDojo** for `content` of the picker dialog.
///
/// The dialog is not a descendant of the shell, so the shell's own handler is
/// off the dispatch path and macOS would disable the menu item.
fn with_about_action(
    content: impl IntoElement,
    picker: &Entity<StartupProfilePickerView>,
    on_about: &StartupProfileAboutCallback,
    cx: &App,
) -> gpui_kit::AnyElement {
    let on_about = on_about.clone();
    div()
        .w_full()
        .when(picker.read(cx).can_open_about(), |el| {
            el.on_action(move |_: &OpenAbout, window, cx| on_about(window, cx))
        })
        .child(content)
        .into_any_element()
}

/// Opens the mandatory startup **Choose a profile** modal dialog.
pub fn open_startup_profile_dialog(
    window: &mut Window,
    cx: &mut App,
    service: Arc<dyn StartupProfileService>,
    busy: ModalBusyLock,
    on_complete: StartupProfileCompleteCallback,
    on_quit: StartupProfileQuitCallback,
    on_about: StartupProfileAboutCallback,
) -> Entity<StartupProfilePickerView> {
    let view = cx.new(|cx| {
        StartupProfilePickerView::new(service, busy.clone(), on_complete, on_quit, window, cx)
    });

    let view_for_escape = view.clone();
    let view_for_confirm = view.clone();
    let view_for_body = view.clone();
    let view_for_footer = view.clone();
    let about_for_body = on_about.clone();

    let config = ModalConfig::new(UiText::localized("profile", "startupTitle"))
        .size(ModalSize::Standard)
        .show_close_button(false)
        .overlay_closable(false)
        .keyboard_closable(true)
        .busy_lock(busy)
        .on_request_close(Rc::new(move |_, window, cx| {
            view_for_escape.update(cx, |picker, cx| picker.handle_escape(window, cx));
        }))
        .on_confirm(Rc::new(move |_, window, cx| {
            view_for_confirm.update(cx, |picker, cx| picker.handle_confirm(window, cx))
        }));

    open_modal_dialog(
        window,
        cx,
        config,
        move |_: &mut Window, cx: &mut App| {
            with_about_action(view_for_body.clone(), &view_for_body, &about_for_body, cx)
        },
        Some(move |_: &mut Window, cx: &mut App| {
            let footer = view_for_footer
                .read(cx)
                .render_footer(view_for_footer.clone(), cx);
            with_about_action(footer, &view_for_footer, &on_about, cx)
        }),
        None,
    );

    view
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_context::{DesktopAppContext, resolve_bootstrap_from_path};
    use crate::i18n::{current_locale, set_locale};
    use crate::local_state::LocalUiState;
    use crate::shell::{AppShell, AppView, WorkspaceId};
    use chrono::Utc;
    use gpui_kit::{BorrowAppContext, TestAppContext, WindowOptions, point, test::TestWindowExt};
    use neondojo::configuration::{
        ConfigurationLocale, ConfigurationMode, ProfileConfiguration, UpdateConfiguration,
        default_profile_configuration,
    };
    use neondojo::domain_error::ErrorKind;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    fn make_profile(id: Uuid, name: &str, cfg: ProfileConfiguration) -> ConfigurationProfile {
        let now = Utc::now();
        ConfigurationProfile {
            id,
            name: name.to_string(),
            revision: 1,
            configuration: cfg,
            created_at: now,
            updated_at: now,
        }
    }

    #[derive(Default)]
    struct MockInner {
        config_state: Option<ConfigurationState>,
        profiles: Vec<ConfigurationProfile>,
        load_errors: VecDeque<DomainError>,
        activate_errors: VecDeque<DomainError>,
        create_errors: VecDeque<DomainError>,
        activate_calls: Vec<(Uuid, ProfileSourceAction)>,
        create_calls: Vec<(String, ProfileSourceAction)>,
    }

    struct MockStartupProfileService {
        inner: Mutex<MockInner>,
    }

    impl MockStartupProfileService {
        fn new(
            profiles: Vec<ConfigurationProfile>,
            active_id: Uuid,
            current: ProfileConfiguration,
        ) -> Arc<Self> {
            let active = profiles
                .iter()
                .find(|p| p.id == active_id)
                .cloned()
                .expect("active profile in list");
            let differences = neondojo::configuration::differences(&active.configuration, &current);
            let state = ConfigurationState {
                revision: 1,
                active_profile: active,
                current_configuration: current,
                dirty: !differences.is_empty(),
                differences,
                profile: None,
            };
            Arc::new(Self {
                inner: Mutex::new(MockInner {
                    config_state: Some(state),
                    profiles,
                    ..MockInner::default()
                }),
            })
        }

        fn push_load_error(&self, err: DomainError) {
            self.inner.lock().unwrap().load_errors.push_back(err);
        }

        fn push_activate_error(&self, err: DomainError) {
            self.inner.lock().unwrap().activate_errors.push_back(err);
        }

        fn push_create_error(&self, err: DomainError) {
            self.inner.lock().unwrap().create_errors.push_back(err);
        }

        fn activate_calls(&self) -> Vec<(Uuid, ProfileSourceAction)> {
            self.inner
                .lock()
                .unwrap()
                .activate_calls
                .iter()
                .map(|(id, act)| {
                    (
                        *id,
                        match act {
                            ProfileSourceAction::Keep => ProfileSourceAction::Keep,
                            ProfileSourceAction::SaveCurrent => ProfileSourceAction::SaveCurrent,
                        },
                    )
                })
                .collect()
        }

        fn create_calls(&self) -> Vec<(String, ProfileSourceAction)> {
            self.inner
                .lock()
                .unwrap()
                .create_calls
                .iter()
                .map(|(name, act)| {
                    (
                        name.clone(),
                        match act {
                            ProfileSourceAction::Keep => ProfileSourceAction::Keep,
                            ProfileSourceAction::SaveCurrent => ProfileSourceAction::SaveCurrent,
                        },
                    )
                })
                .collect()
        }

        fn profile_names(&self) -> Vec<String> {
            self.inner
                .lock()
                .unwrap()
                .profiles
                .iter()
                .map(|p| p.name.clone())
                .collect()
        }
    }

    impl StartupProfileService for MockStartupProfileService {
        fn load(&self) -> StartupProfileFuture<(ConfigurationState, Vec<ConfigurationProfile>)> {
            let result = {
                let mut guard = self.inner.lock().unwrap();
                if let Some(err) = guard.load_errors.pop_front() {
                    Err(err)
                } else {
                    Ok((
                        guard.config_state.clone().expect("state"),
                        guard.profiles.clone(),
                    ))
                }
            };
            Box::pin(async move { result })
        }

        fn activate(
            &self,
            id: Uuid,
            input: ActivateConfigurationProfile,
        ) -> StartupProfileFuture<ConfigurationState> {
            let result = {
                let mut guard = self.inner.lock().unwrap();
                guard.activate_calls.push((
                    id,
                    match input.source_action {
                        ProfileSourceAction::Keep => ProfileSourceAction::Keep,
                        ProfileSourceAction::SaveCurrent => ProfileSourceAction::SaveCurrent,
                    },
                ));
                if let Some(err) = guard.activate_errors.pop_front() {
                    Err(err)
                } else {
                    let current_state = guard.config_state.clone().expect("state");
                    if id == current_state.active_profile.id {
                        Ok(current_state)
                    } else {
                        if matches!(input.source_action, ProfileSourceAction::SaveCurrent)
                            && let Some(src) = guard
                                .profiles
                                .iter_mut()
                                .find(|p| p.id == current_state.active_profile.id)
                        {
                            src.configuration = input.current_configuration.clone();
                            src.revision += 1;
                        }
                        let target = guard
                            .profiles
                            .iter()
                            .find(|p| p.id == id)
                            .cloned()
                            .expect("target profile");
                        let next = ConfigurationState {
                            revision: current_state.revision + 1,
                            active_profile: target.clone(),
                            current_configuration: target.configuration,
                            dirty: false,
                            differences: Vec::new(),
                            profile: None,
                        };
                        guard.config_state = Some(next.clone());
                        Ok(next)
                    }
                }
            };
            Box::pin(async move { result })
        }

        fn create_default(
            &self,
            input: CreateDefaultConfigurationProfile,
        ) -> StartupProfileFuture<ConfigurationState> {
            let result = {
                let mut guard = self.inner.lock().unwrap();
                guard.create_calls.push((
                    input.name.clone(),
                    match input.source_action {
                        ProfileSourceAction::Keep => ProfileSourceAction::Keep,
                        ProfileSourceAction::SaveCurrent => ProfileSourceAction::SaveCurrent,
                    },
                ));
                if let Some(err) = guard.create_errors.pop_front() {
                    Err(err)
                } else if guard
                    .profiles
                    .iter()
                    .any(|p| p.name.eq_ignore_ascii_case(input.name.trim()))
                {
                    let mut err = DomainError::conflict("A profile with this name already exists");
                    err.body.code = Some("duplicate_name".into());
                    Err(err)
                } else {
                    let current_state = guard.config_state.clone().expect("state");
                    if matches!(input.source_action, ProfileSourceAction::SaveCurrent)
                        && let Some(src) = guard
                            .profiles
                            .iter_mut()
                            .find(|p| p.id == current_state.active_profile.id)
                    {
                        src.configuration = input.current_configuration.clone();
                        src.revision += 1;
                    }
                    let created = make_profile(
                        Uuid::new_v4(),
                        input.name.trim(),
                        default_profile_configuration(),
                    );
                    guard.profiles.push(created.clone());
                    guard.profiles.sort_by(|a, b| a.name.cmp(&b.name));
                    let next = ConfigurationState {
                        revision: current_state.revision + 1,
                        active_profile: created.clone(),
                        current_configuration: created.configuration.clone(),
                        dirty: false,
                        differences: Vec::new(),
                        profile: Some(created),
                    };
                    guard.config_state = Some(next.clone());
                    Ok(next)
                }
            };
            Box::pin(async move { result })
        }
    }

    fn open_shell_with_mock(
        cx: &mut TestAppContext,
        locale: Locale,
        service: Arc<dyn StartupProfileService>,
    ) -> (gpui_kit::AnyWindowHandle, Entity<AppShell>) {
        let local = LocalUiState {
            locale: locale.code().to_string(),
            ..LocalUiState::default()
        };
        let (window, shell) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                crate::configure_app(local, false, cx);
                set_locale(locale, cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| AppShell::new(None, window, cx))
                })
            })
            .expect("open test window");
        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |s, cx| {
                s.open_startup_profile_picker(service, window, cx)
            });
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
        })
        .unwrap();
        (window, shell)
    }

    #[gpui_kit::test]
    async fn keyboard_navigation_and_non_bypass_work_in_english_and_german(
        cx: &mut TestAppContext,
    ) {
        for (locale, expected_title, expected_continue, expected_create, expected_quit) in [
            (
                Locale::En,
                "Choose a profile",
                "Continue",
                "Create profile…",
                "Quit NeonDojo",
            ),
            (
                Locale::De,
                "Profil wählen",
                "Fortfahren",
                "Profil erstellen …",
                "NeonDojo beenden",
            ),
        ] {
            let standard_id = Uuid::new_v4();
            let club_id = Uuid::new_v4();
            let mut club_cfg = default_profile_configuration();
            club_cfg.appearance.mode = ConfigurationMode::Dark;
            let service = MockStartupProfileService::new(
                vec![
                    make_profile(club_id, "Club", club_cfg),
                    make_profile(standard_id, "Standard", default_profile_configuration()),
                ],
                standard_id,
                default_profile_configuration(),
            );
            let (window, shell) = open_shell_with_mock(cx, locale, service.clone());

            cx.update_window(window, |_, window, cx| {
                assert!(shell.read(cx).is_awaiting_startup_profile());
                assert!(window.has_active_dialog(cx));
                assert!(window.find("startup-profile-gate").visible());
                assert!(window.try_find("home-screen").is_none());

                assert_eq!(I18n::t(locale, "profile", "startupTitle"), expected_title);
                assert_eq!(
                    window.find("startup-profile-continue").label(),
                    Some(expected_continue)
                );
                assert_eq!(
                    window.find("startup-profile-create-open").label(),
                    Some(expected_create)
                );
                assert_eq!(
                    window.find("startup-profile-quit").label(),
                    Some(expected_quit)
                );

                let picker = shell
                    .read(cx)
                    .active_startup_profile_picker()
                    .expect("picker")
                    .clone();
                assert_eq!(picker.read(cx).selected_profile_id(), Some(standard_id));

                // Workspace shortcuts cannot bypass the startup picker.
                window.press("cmd-2", cx);
                window.press("cmd-,", cx);
                window.press("cmd-k", cx);
                window.render_frame(cx);
                assert_eq!(shell.read(cx).active_view(), AppView::Home);
                assert!(shell.read(cx).is_awaiting_startup_profile());

                // Escape and clicking outside cannot bypass selection.
                window.press("escape", cx);
                window.click_at("neondojo-app-shell", point(px(8.0), px(8.0)), cx);
                window.render_frame(cx);
                assert!(window.has_active_dialog(cx));
                assert!(shell.read(cx).is_awaiting_startup_profile());

                // Focus the selected profile option (or press Escape to keep picker focused)
                // and verify arrow navigation + Home/End + Enter confirmation.
                window.click(
                    SharedString::from(format!("startup-profile-option-{standard_id}")),
                    cx,
                );
                window.render_frame(cx);
                window.press("up", cx);
                window.render_frame(cx);
                assert_eq!(picker.read(cx).selected_profile_id(), Some(club_id));
                window.press("down", cx);
                window.render_frame(cx);
                assert_eq!(picker.read(cx).selected_profile_id(), Some(standard_id));
                window.press("home", cx);
                window.render_frame(cx);
                assert_eq!(picker.read(cx).selected_profile_id(), Some(club_id));
                window.press("enter", cx);
            })
            .unwrap();

            cx.run_until_parked();
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                assert!(!window.has_active_dialog(cx));
                assert!(!shell.read(cx).is_awaiting_startup_profile());
                assert!(window.find("home-screen").visible());
                assert_eq!(shell.read(cx).profile_summary().name, "Club");
                assert_eq!(service.activate_calls().len(), 1);
                assert_eq!(service.activate_calls()[0].0, club_id);
            })
            .unwrap();
        }
    }

    #[gpui_kit::test]
    async fn switching_from_modified_profile_follows_save_and_discard_flows_including_new_profile(
        cx: &mut TestAppContext,
    ) {
        let standard_id = Uuid::new_v4();
        let club_id = Uuid::new_v4();
        let mut modified = default_profile_configuration();
        modified.general.player_name = "Edited".into();

        // 1. Continuing with modified current profile preserves modifications without prompting.
        let keep_service = MockStartupProfileService::new(
            vec![
                make_profile(club_id, "Club", default_profile_configuration()),
                make_profile(standard_id, "Standard", default_profile_configuration()),
            ],
            standard_id,
            modified.clone(),
        );
        let (window, shell) = open_shell_with_mock(cx, Locale::En, keep_service.clone());
        cx.update_window(window, |_, window, cx| {
            window.click("startup-profile-continue", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(!shell.read(cx).is_awaiting_startup_profile());
            assert_eq!(shell.read(cx).profile_summary().name, "Standard");
            assert!(shell.read(cx).profile_summary().modified);
        })
        .unwrap();

        // 2. Switching to another existing profile prompts Save / Discard / Cancel.
        for (choice, expect_save) in [("Save and switch", true), ("Discard and switch", false)] {
            let service = MockStartupProfileService::new(
                vec![
                    make_profile(club_id, "Club", default_profile_configuration()),
                    make_profile(standard_id, "Standard", default_profile_configuration()),
                ],
                standard_id,
                modified.clone(),
            );
            let (window, shell) = open_shell_with_mock(cx, Locale::En, service.clone());
            cx.update_window(window, |_, window, cx| {
                window.click(
                    SharedString::from(format!("startup-profile-option-{club_id}")),
                    cx,
                );
                window.render_frame(cx);
                window.click("startup-profile-continue", cx);
            })
            .unwrap();
            let (title, detail) = cx.pending_prompt().expect("switch prompt");
            assert_eq!(title, "Switch profile");
            assert!(detail.contains("Club"));
            cx.simulate_prompt_answer("Cancel");
            cx.run_until_parked();
            assert!(service.activate_calls().is_empty());

            cx.update_window(window, |_, window, cx| {
                window.click("startup-profile-continue", cx);
            })
            .unwrap();
            cx.simulate_prompt_answer(choice);
            cx.run_until_parked();
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                assert!(!shell.read(cx).is_awaiting_startup_profile());
                assert_eq!(shell.read(cx).profile_summary().name, "Club");
                assert!(!shell.read(cx).profile_summary().modified);
            })
            .unwrap();
            let calls = service.activate_calls();
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].0, club_id);
            assert_eq!(
                matches!(calls[0].1, ProfileSourceAction::SaveCurrent),
                expect_save
            );
        }

        // 3. Switching to a newly created profile also follows Save and switch / Discard and switch.
        for (choice, expect_save) in [("Save and switch", true), ("Discard and switch", false)] {
            let service = MockStartupProfileService::new(
                vec![make_profile(
                    standard_id,
                    "Standard",
                    default_profile_configuration(),
                )],
                standard_id,
                modified.clone(),
            );
            let (window, shell) = open_shell_with_mock(cx, Locale::En, service.clone());
            cx.update_window(window, |_, window, cx| {
                window.click("startup-profile-create-open", cx);
                window.render_frame(cx);
                let picker = shell
                    .read(cx)
                    .active_startup_profile_picker()
                    .unwrap()
                    .clone();
                let name_input = picker.read(cx).name_input().clone();
                name_input.update(cx, |input, cx| {
                    input.set_value("Tournament", window, cx);
                });
                window.render_frame(cx);
                window.click("startup-profile-create-submit", cx);
            })
            .unwrap();
            let (title, detail) = cx.pending_prompt().expect("switch prompt on create");
            assert_eq!(title, "Switch profile");
            assert!(detail.contains("Tournament"));
            cx.simulate_prompt_answer(choice);
            cx.run_until_parked();
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                assert!(!shell.read(cx).is_awaiting_startup_profile());
                assert_eq!(shell.read(cx).profile_summary().name, "Tournament");
                assert!(!shell.read(cx).profile_summary().modified);
            })
            .unwrap();
            let calls = service.create_calls();
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].0, "Tournament");
            assert_eq!(
                matches!(calls[0].1, ProfileSourceAction::SaveCurrent),
                expect_save
            );
        }
    }

    #[gpui_kit::test]
    async fn errors_on_load_activate_and_create_allow_retry_without_duplicates(
        cx: &mut TestAppContext,
    ) {
        let standard_id = Uuid::new_v4();
        let service = MockStartupProfileService::new(
            vec![make_profile(
                standard_id,
                "Standard",
                default_profile_configuration(),
            )],
            standard_id,
            default_profile_configuration(),
        );
        service.push_load_error(DomainError::new(
            ErrorKind::Internal,
            "disk temporarily busy",
        ));
        service.push_activate_error(DomainError::new(
            ErrorKind::Internal,
            "transient activation failure",
        ));
        service.push_create_error(DomainError::new(
            ErrorKind::Internal,
            "transient create failure",
        ));

        let (window, shell) = open_shell_with_mock(cx, Locale::En, service.clone());

        // 1. Load failure shows actionable error + Retry; Retry succeeds.
        cx.update_window(window, |_, window, cx| {
            assert!(window.find("startup-profile-load-error").visible());
            assert!(window.find("startup-profile-error-banner").visible());
            assert!(window.find("startup-profile-quit").visible());
            window.click("startup-profile-retry", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("startup-profile-picker-body").visible());
            // 2. Activation failure stays in picker and shows error.
            window.click("startup-profile-continue", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(window.find("startup-profile-error-banner").visible());

            // 3. Create mode: invalid name rejected, Cancel returns to picker, Escape returns to picker.
            window.click("startup-profile-create-open", cx);
            window.render_frame(cx);
            assert!(window.find("startup-profile-create-body").visible());
            window.click("startup-profile-create-submit", cx);
            window.render_frame(cx);
            assert!(window.find("startup-profile-name-error").visible());
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(window.find("startup-profile-picker-body").visible());

            // Enter create mode again; transient create failure leaves no duplicate, retry succeeds.
            window.click("startup-profile-create-open", cx);
            window.render_frame(cx);
            let picker = shell
                .read(cx)
                .active_startup_profile_picker()
                .unwrap()
                .clone();
            let name_input = picker.read(cx).name_input().clone();
            name_input.update(cx, |input, cx| {
                input.set_value("Practice", window, cx);
            });
            window.click("startup-profile-create-submit", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(window.find("startup-profile-error-banner").visible());
            assert_eq!(service.profile_names(), vec!["Standard"]);
            // Retry creation -> succeeds with exactly one created profile.
            window.click("startup-profile-create-submit", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            assert!(!shell.read(cx).is_awaiting_startup_profile());
            assert_eq!(shell.read(cx).profile_summary().name, "Practice");
            assert_eq!(service.profile_names(), vec!["Practice", "Standard"]);
        })
        .unwrap();
    }

    /// About opens over the picker from a profile row, the name field and a
    /// failed load, and closing it leaves the profile choice as it was.
    #[gpui_kit::test]
    async fn about_opens_over_picker_without_bypassing_it(cx: &mut TestAppContext) {
        let standard_id = Uuid::new_v4();
        let club_id = Uuid::new_v4();
        let service = MockStartupProfileService::new(
            vec![
                make_profile(club_id, "Club", default_profile_configuration()),
                make_profile(standard_id, "Standard", default_profile_configuration()),
            ],
            standard_id,
            default_profile_configuration(),
        );
        let (window, shell) = open_shell_with_mock(cx, Locale::En, service.clone());
        let picker = cx.read(|cx| {
            shell
                .read(cx)
                .active_startup_profile_picker()
                .expect("picker")
                .clone()
        });

        let about_and_back = |cx: &mut TestAppContext| {
            let focused = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    assert!(window.is_action_available(&OpenAbout, cx));
                    window.dispatch_action(Box::new(OpenAbout), cx);
                    window.focused(cx).expect("focus in the picker")
                })
                .unwrap();
            cx.run_until_parked();
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                assert!(window.find("about-modal-body").visible());
                // About neither stacks twice nor opens a way past the picker.
                assert!(!window.is_action_available(&OpenAbout, cx));
                window.press("cmd-2", cx);
                window.press("enter", cx);
                window.render_frame(cx);
                assert!(shell.read(cx).is_awaiting_startup_profile());
                assert_eq!(shell.read(cx).active_view(), AppView::Home);

                window.press("escape", cx);
                window.render_frame(cx);
                assert!(window.try_find("about-modal-body").is_none());
                assert!(window.has_active_dialog(cx));
                assert!(shell.read(cx).is_awaiting_startup_profile());
                assert_eq!(window.focused(cx), Some(focused));
            })
            .unwrap();
            cx.run_until_parked();
        };

        about_and_back(cx);

        cx.update_window(window, |_, window, cx| {
            picker.update(cx, |view, cx| view.enter_create_mode(window, cx));
            window.render_frame(cx);
        })
        .unwrap();
        about_and_back(cx);
        assert_eq!(
            cx.read(|cx| picker.read(cx).mode().clone()),
            PickerMode::Create
        );

        service.push_load_error(DomainError::invalid("no profiles"));
        cx.update_window(window, |_, window, cx| {
            picker.update(cx, |view, cx| {
                view.cancel_create_mode(window, cx);
                view.load_profiles(window, cx);
            });
            window.render_frame(cx);
            // The pending load would take focus back from About.
            assert!(!window.is_action_available(&OpenAbout, cx));
        })
        .unwrap();
        cx.run_until_parked();
        assert!(matches!(
            cx.read(|cx| picker.read(cx).mode().clone()),
            PickerMode::LoadFailed(_)
        ));
        about_and_back(cx);

        // The picker still works from the keyboard after About closed.
        cx.update_window(window, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.run_until_parked();
        about_and_back(cx);
        cx.update_window(window, |_, window, cx| {
            window.press("up", cx);
            window.render_frame(cx);
            assert_eq!(picker.read(cx).selected_profile_id(), Some(club_id));
            window.press("enter", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            assert!(!shell.read(cx).is_awaiting_startup_profile());
        })
        .unwrap();
        assert_eq!(service.activate_calls().len(), 1);
    }

    /// The answer to the Save or Discard question closes the topmost dialog, so
    /// About must not open while it is pending.
    #[gpui_kit::test]
    async fn about_is_unavailable_while_a_profile_switch_is_confirmed(cx: &mut TestAppContext) {
        let standard_id = Uuid::new_v4();
        let club_id = Uuid::new_v4();
        let mut modified = default_profile_configuration();
        modified.appearance.mode = ConfigurationMode::Dark;
        let service = MockStartupProfileService::new(
            vec![
                make_profile(club_id, "Club", default_profile_configuration()),
                make_profile(standard_id, "Standard", default_profile_configuration()),
            ],
            standard_id,
            modified,
        );
        let (window, shell) = open_shell_with_mock(cx, Locale::En, service);
        cx.update_window(window, |_, window, cx| {
            window.press("up", cx);
            window.render_frame(cx);
            assert!(window.is_action_available(&OpenAbout, cx));
            window.press("enter", cx);
            window.render_frame(cx);
            assert!(!window.is_action_available(&OpenAbout, cx));
        })
        .unwrap();
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.is_action_available(&OpenAbout, cx));
            assert!(shell.read(cx).is_awaiting_startup_profile());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn quit_button_is_available_from_picker_and_marks_exit_confirmed(
        cx: &mut TestAppContext,
    ) {
        let standard_id = Uuid::new_v4();
        let service = MockStartupProfileService::new(
            vec![make_profile(
                standard_id,
                "Standard",
                default_profile_configuration(),
            )],
            standard_id,
            default_profile_configuration(),
        );
        let (window, shell) = open_shell_with_mock(cx, Locale::En, service);
        cx.update_window(window, |_, window, cx| {
            assert!(window.find("startup-profile-quit").visible());
            window.click("startup-profile-quit", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(cx.read(|cx| shell.read(cx).is_exit_confirmed()));
    }

    #[gpui_kit::test]
    async fn fresh_library_creates_profile_and_persists_across_relaunch(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let lib_path = dir.path().join("fresh.sqlite3");
        let bootstrap_path = dir.path().join("bootstrap.json");

        // Launch 1: fresh SQLite library -> Standard preselected -> create "Tournament".
        let (window, shell) = cx.update(|cx| {
            cx.background_executor().allow_parking();
            gpui_kit::init(cx);
            TokioBridge::init(cx).unwrap();
            crate::configure_app(LocalUiState::default(), false, cx);
            let mut resolved = resolve_bootstrap_from_path(&bootstrap_path, &[]);
            resolved.library = Some(lib_path.clone());
            resolved.create_library_if_missing = true;
            cx.set_global(DesktopAppContext::new(resolved));
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |s, cx| s.boot_backend_async(window, cx));
        })
        .unwrap();

        for _ in 0..40 {
            cx.run_until_parked();
            let ready = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window
                        .try_find("startup-profile-picker-body")
                        .is_some_and(|el| el.visible())
                })
                .unwrap();
            if ready {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }

        cx.update_window(window, |_, window, cx| {
            assert!(window.find("startup-profile-picker-body").visible());
            assert!(shell.read(cx).is_awaiting_startup_profile());
            assert!(window.try_find("home-screen").is_none());
            window.click("startup-profile-create-open", cx);
            window.render_frame(cx);
            let picker = shell
                .read(cx)
                .active_startup_profile_picker()
                .unwrap()
                .clone();
            let name_input = picker.read(cx).name_input().clone();
            name_input.update(cx, |input, cx| {
                input.set_value("Tournament", window, cx);
            });
            window.click("startup-profile-create-submit", cx);
        })
        .unwrap();

        for _ in 0..40 {
            cx.run_until_parked();
            let done = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    !shell.read(cx).is_awaiting_startup_profile()
                })
                .unwrap();
            if done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }

        cx.update_window(window, |_, window, cx| {
            assert!(!window.has_active_dialog(cx));
            assert!(window.find("home-screen").visible());
            assert_eq!(shell.read(cx).profile_summary().name, "Tournament");
            // Modify Tournament's locale to De so Launch 2 verifies modified settings preservation.
        })
        .unwrap();

        let facade = cx.read(|cx| cx.global::<DesktopAppContext>().facade().unwrap());
        let handle = cx.read(TokioBridge::handle);
        handle.block_on(async {
            let current = facade.get_configuration().await.unwrap();
            let mut updated = current.current_configuration.clone();
            updated.general.locale = ConfigurationLocale::De;
            updated.general.player_name = "Relaunch".into();
            facade
                .save_configuration(UpdateConfiguration {
                    expected_revision: current.revision,
                    configuration: updated,
                })
                .await
                .unwrap();
        });

        // Shut down Launch 1 runtime cleanly before Launch 2.
        let runtime = cx.update(|cx| {
            cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.take_runtime_for_shutdown())
        });
        if let Some(rt) = runtime {
            handle.block_on(crate::app_context::shutdown_core_runtime(rt));
        }

        // Launch 2: relaunch on the same SQLite library -> Tournament is listed and preselected.
        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |s, cx| s.boot_backend_async(window, cx));
        })
        .unwrap();
        for _ in 0..40 {
            cx.run_until_parked();
            let ready = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window
                        .try_find("startup-profile-picker-body")
                        .is_some_and(|el| el.visible())
                })
                .unwrap();
            if ready {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }

        cx.update_window(window, |_, window, cx| {
            let picker = shell
                .read(cx)
                .active_startup_profile_picker()
                .unwrap()
                .clone();
            let names: Vec<String> = picker
                .read(cx)
                .profiles
                .iter()
                .map(|p| p.name.clone())
                .collect();
            assert_eq!(names, vec!["Standard", "Tournament"]);
            let tournament_id = picker
                .read(cx)
                .profiles
                .iter()
                .find(|p| p.name == "Tournament")
                .unwrap()
                .id;
            assert_eq!(picker.read(cx).selected_profile_id(), Some(tournament_id));
            window.click("startup-profile-continue", cx);
        })
        .unwrap();

        for _ in 0..40 {
            cx.run_until_parked();
            let done = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    !shell.read(cx).is_awaiting_startup_profile()
                })
                .unwrap();
            if done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }

        cx.update_window(window, |_, window, cx| {
            assert!(!window.has_active_dialog(cx));
            assert!(window.find("home-screen").visible());
            assert_eq!(shell.read(cx).profile_summary().name, "Tournament");
            assert!(shell.read(cx).profile_summary().modified);
            assert_eq!(current_locale(cx), Locale::De);
            // Workspace is now usable.
            window.press("cmd-2", cx);
            window.render_frame(cx);
            assert_eq!(
                shell.read(cx).active_view(),
                AppView::Workspace(WorkspaceId::Analysis)
            );
        })
        .unwrap();

        let runtime = cx.update(|cx| {
            cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.take_runtime_for_shutdown())
        });
        if let Some(rt) = runtime {
            handle.block_on(crate::app_context::shutdown_core_runtime(rt));
        }
    }

    #[gpui_kit::test]
    async fn existing_single_profile_library_requires_confirmation_and_preserves_modifications(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let lib_path = dir.path().join("single.sqlite3");
        let bootstrap_path = dir.path().join("bootstrap.json");

        let (window, shell) = cx.update(|cx| {
            cx.background_executor().allow_parking();
            gpui_kit::init(cx);
            TokioBridge::init(cx).unwrap();
            let handle = TokioBridge::handle(cx);
            handle.block_on(async {
                let seeded_runtime = neondojo::runtime::CoreRuntime::start(
                    neondojo::runtime::CoreConfig::on_library(lib_path.clone()),
                )
                .await
                .unwrap();
                let facade = seeded_runtime.facade();
                let state = facade.get_configuration().await.unwrap();
                let mut modified = state.current_configuration.clone();
                modified.general.player_name = "Solo".into();
                modified.general.locale = ConfigurationLocale::De;
                facade
                    .save_configuration(UpdateConfiguration {
                        expected_revision: state.revision,
                        configuration: modified,
                    })
                    .await
                    .unwrap();
                seeded_runtime.shutdown().await.unwrap();
            });
            crate::configure_app(LocalUiState::default(), false, cx);
            let mut resolved = resolve_bootstrap_from_path(&bootstrap_path, &[]);
            resolved.library = Some(lib_path.clone());
            resolved.create_library_if_missing = false;
            cx.set_global(DesktopAppContext::new(resolved));
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |s, cx| s.boot_backend_async(window, cx));
        })
        .unwrap();

        for _ in 0..40 {
            cx.run_until_parked();
            let ready = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window
                        .try_find("startup-profile-picker-body")
                        .is_some_and(|el| el.visible())
                })
                .unwrap();
            if ready {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }

        cx.update_window(window, |_, window, cx| {
            assert!(shell.read(cx).is_awaiting_startup_profile());
            assert!(window.has_active_dialog(cx));
            assert!(window.try_find("home-screen").is_none());
            let picker = shell
                .read(cx)
                .active_startup_profile_picker()
                .unwrap()
                .clone();
            assert_eq!(picker.read(cx).profiles.len(), 1);
            assert_eq!(picker.read(cx).profiles[0].name, "Standard");
            window.click("startup-profile-continue", cx);
        })
        .unwrap();

        for _ in 0..40 {
            cx.run_until_parked();
            let done = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    !shell.read(cx).is_awaiting_startup_profile()
                })
                .unwrap();
            if done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }

        cx.update_window(window, |_, window, cx| {
            assert!(!window.has_active_dialog(cx));
            assert!(window.find("home-screen").visible());
            assert_eq!(shell.read(cx).profile_summary().name, "Standard");
            assert!(shell.read(cx).profile_summary().modified);
            assert_eq!(current_locale(cx), Locale::De);
        })
        .unwrap();

        let handle = cx.read(TokioBridge::handle);
        let runtime = cx.update(|cx| {
            cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.take_runtime_for_shutdown())
        });
        if let Some(rt) = runtime {
            handle.block_on(crate::app_context::shutdown_core_runtime(rt));
        }
    }
}
