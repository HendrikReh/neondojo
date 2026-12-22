//! Players workspace modals:
//! - Edit Player (`PlayerEditDialogView`): profile details + aliases + unsaved-discard guard + 409 reload recovery
//! - Merge Players (`PlayerMergeDialogView`): seeded candidate search + target/source compare + 409 reload recovery
//! - Virtual Profile Name (`VirtualProfileNameDialogView`): create / rename + unsaved-discard guard + 409 recovery
//! - Virtual Profile Member (`VirtualProfileMemberDialogView`): search & add member + 409 reload recovery
//! - Virtual Profile Delete (`VirtualProfileDeleteDialogView`): confirm delete + 409 reload recovery

use crate::i18n::{current_locale, format_domain_error, format_facade_task_result};
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::choice::ChoiceGroup;
use crate::ui::deck_picker::deck_picker;
use crate::ui::engine_choices::{
    EnginePurpose, analysis_engine, depth_radios, engine_radios, supported_depth_or_first,
};
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{
    ModalBusyLock, ModalConfig, ModalSize, dialog_card, dialog_footer_row, dialog_section_card,
    open_modal_dialog,
};
use crate::ui::searchable_select::searchable_select;
use crate::ui::tags::tag_lines;
use crate::workspaces::players::summary::merge_search_seed;
use crate::workspaces::players::{PlayersWorkspace, spawn_facade_read, spawn_facade_write};
use crate::workspaces::positions::decision_dialogs::format_decision_deck_outcome;
use gpui_kit::{
    App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, Role, SharedString, StatefulInteractiveElement, Styled, Subscription, Task,
    TestSupportExt, Window,
    base::StyledExt,
    component::{
        WindowExt,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        searchable_list::SearchableListItem,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::api::{MatchAnalysisEngine, MatchAnalysisRequest};
use neondojo::domain_error::{DomainError, ErrorKind};
use neondojo::learning::Deck;
use neondojo::player_directory::{
    PLAYER_ALIAS_PLATFORMS, PlayerAliasWrite, PlayerDetails, PlayerNameWrite, PlayerProfileWrite,
    PlayerQuery, PlayerSearchHit, PlayerSort, PlayerSortDirection, VirtualPlayerDetails,
    VirtualPlayerProfile, countries, country_for_code,
};
use neondojo::recurring_mistakes::MistakeReference;
use neondojo::settings::EngineInfo;
use neondojo_i18n::{I18n, Locale, Param, compare_locale_base, format_int};
use std::rc::Rc;
use std::sync::LazyLock;
use uuid::Uuid;

pub fn is_revision_conflict(err: &DomainError) -> bool {
    matches!(err.kind, ErrorKind::Conflict | ErrorKind::NotFound)
}

// ---------------------------------------------------------------------------
// Edit Player Dialog
// ---------------------------------------------------------------------------

#[derive(Clone, Hash)]
struct CountryOption {
    code: &'static str,
    label: SharedString,
}

impl SearchableListItem for CountryOption {
    type Value = &'static str;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.code
    }
}

fn country_options(locale: Locale) -> Vec<CountryOption> {
    fn build(locale: Locale) -> Vec<CountryOption> {
        let mut options = countries()
            .iter()
            .map(|&country| {
                let name = super::country_name(locale, country);
                (
                    name,
                    CountryOption {
                        code: country.alpha3,
                        label: format!("{} {name} ({})", country.flag(), country.alpha3).into(),
                    },
                )
            })
            .collect::<Vec<_>>();
        options.sort_by(|(a, _), (b, _)| compare_locale_base(locale, a, b).then(a.cmp(b)));
        std::iter::once(CountryOption {
            code: "",
            label: I18n::t(locale, "player-directory", "noCountry").into(),
        })
        .chain(options.into_iter().map(|(_, option)| option))
        .collect()
    }

    static EN: LazyLock<Vec<CountryOption>> = LazyLock::new(|| build(Locale::En));
    static DE: LazyLock<Vec<CountryOption>> = LazyLock::new(|| build(Locale::De));
    match locale {
        Locale::En => EN.clone(),
        Locale::De => DE.clone(),
    }
}

pub(super) fn pr_input_text(locale: Locale, pr: Option<f64>) -> String {
    let value = pr.map(|value| value.to_string()).unwrap_or_default();
    match locale {
        Locale::En => value,
        Locale::De => value.replace('.', ","),
    }
}

struct PlayerEditDialogView {
    details: PlayerDetails,
    first_input: Entity<InputState>,
    last_input: Entity<InputState>,
    country_code: Option<String>,
    birth_year_input: Entity<InputState>,
    pr_input: Entity<InputState>,
    comment_input: Entity<TextareaState>,
    tags_input: Entity<TextareaState>,
    alias_platform: &'static str,
    alias_name_input: Entity<InputState>,
    confirm_discard: bool,
    conflict: Option<SharedString>,
    error: Option<SharedString>,
    saved_notice: bool,
    busy: ModalBusyLock,
    parent: Entity<PlayersWorkspace>,
    _subs: Vec<Subscription>,
    _task: Option<Task<()>>,
}

impl PlayerEditDialogView {
    fn new(
        details: PlayerDetails,
        busy: ModalBusyLock,
        parent: Entity<PlayersWorkspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = current_locale(cx);
        let first_val = details.profile.first_name.clone();
        let last_val = details.profile.last_name.clone();

        let first_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(first_val)
                .placeholder(I18n::t(locale, "player-directory", "first"))
        });
        let last_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(last_val)
                .placeholder(I18n::t(locale, "player-directory", "last"))
        });
        let country_code = details.profile.country_code.clone();
        let birth_year_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(
                details
                    .birth_year
                    .map(|year| year.to_string())
                    .unwrap_or_default(),
            )
        });
        let pr_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(pr_input_text(locale, details.profile_pr))
        });
        let comment_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .default_value(details.comment.clone())
        });
        let tags_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder(I18n::t(locale, "annotation", "tagEntryLines"))
                .default_value(details.tags.join("\n"))
        });
        let alias_name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(I18n::t(locale, "player-directory", "alias"))
        });

        let mut subs = Vec::new();
        for input in [
            &first_input,
            &last_input,
            &birth_year_input,
            &pr_input,
            &alias_name_input,
        ] {
            subs.push(cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.draft_changed(cx);
                }
            }));
        }
        for input in [&comment_input, &tags_input] {
            subs.push(cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.draft_changed(cx);
                }
            }));
        }

        Self {
            details,
            first_input,
            last_input,
            country_code,
            birth_year_input,
            pr_input,
            comment_input,
            tags_input,
            alias_platform: "",
            alias_name_input,
            confirm_discard: false,
            conflict: None,
            error: None,
            saved_notice: false,
            busy,
            parent,
            _subs: subs,
            _task: None,
        }
    }

    fn draft_changed(&mut self, cx: &mut Context<Self>) {
        self.confirm_discard = false;
        self.saved_notice = false;
        cx.notify();
    }

    fn reset_profile_inputs(
        &mut self,
        details: &PlayerDetails,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.country_code.clone_from(&details.profile.country_code);
        let locale = current_locale(cx);
        for (input, value) in [
            (&self.first_input, details.profile.first_name.clone()),
            (&self.last_input, details.profile.last_name.clone()),
            (
                &self.birth_year_input,
                details
                    .birth_year
                    .map(|year| year.to_string())
                    .unwrap_or_default(),
            ),
            (&self.pr_input, pr_input_text(locale, details.profile_pr)),
        ] {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        for (input, value) in [
            (&self.comment_input, details.comment.clone()),
            (&self.tags_input, details.tags.join("\n")),
        ] {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
    }

    fn is_dirty(&self, cx: &App) -> bool {
        let details = &self.details;
        self.first_input.read(cx).value().trim() != details.profile.first_name
            || self.last_input.read(cx).value().trim() != details.profile.last_name
            || self.country_code != details.profile.country_code
            || self.birth_year_input.read(cx).value().trim()
                != details
                    .birth_year
                    .map(|year| year.to_string())
                    .unwrap_or_default()
            || self.pr_input.read(cx).value().trim().replace(',', ".")
                != pr_input_text(Locale::En, details.profile_pr)
            || *self.comment_input.read(cx).value() != details.comment
            || tag_lines(&self.tags_input.read(cx).value()) != details.tags
            || !self.alias_name_input.read(cx).value().trim().is_empty()
    }

    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        if self.is_dirty(cx) && !self.confirm_discard {
            self.confirm_discard = true;
            cx.notify();
            return;
        }
        window.close_dialog(cx);
    }

    fn save_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        let id = self.details.profile.id;
        let locale = current_locale(cx);
        let birth_year_text = self.birth_year_input.read(cx).value();
        let birth_year = match birth_year_text.trim() {
            "" => None,
            text => match text.parse::<i32>() {
                Ok(year) => Some(year),
                Err(_) => {
                    self.error =
                        Some(I18n::t(locale, "player-directory", "invalidBirthYear").into());
                    cx.notify();
                    return;
                }
            },
        };
        let pr_text = self.pr_input.read(cx).value();
        let profile_pr = match pr_text.trim() {
            "" => None,
            text => match text.replace(',', ".").parse::<f64>() {
                Ok(pr) => Some(pr),
                Err(_) => {
                    self.error =
                        Some(I18n::t(locale, "player-directory", "invalidProfilePr").into());
                    cx.notify();
                    return;
                }
            },
        };
        let input = PlayerProfileWrite {
            name: PlayerNameWrite {
                first_name: self.first_input.read(cx).value().trim().to_owned(),
                last_name: self.last_input.read(cx).value().trim().to_owned(),
                version: self.details.profile.version,
            },
            country_code: self.country_code.clone(),
            birth_year,
            profile_pr,
            comment: self.comment_input.read(cx).value().to_string(),
            tags: tag_lines(&self.tags_input.read(cx).value()),
        };
        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade.update_player_profile(id, input).await
        }) else {
            return;
        };

        self.busy.set_busy_cx(true, cx);
        self.error = None;
        self.conflict = None;
        self.confirm_discard = false;
        cx.notify();

        let parent = self.parent.clone();
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = write_task.await;
            let _ = this.update_in(cx, |dlg, window, cx| {
                dlg.busy.set_busy_cx(false, cx);
                match res {
                    Ok(Ok(updated)) => {
                        dlg.reset_profile_inputs(&updated, window, cx);
                        dlg.details = updated.clone();
                        dlg.saved_notice = true;
                        parent.update(cx, |ws, cx| ws.on_player_updated(updated, cx));
                    }
                    Ok(Err(err)) => {
                        let msg: SharedString = format_domain_error(locale, &err).into();
                        if is_revision_conflict(&err) {
                            dlg.conflict = Some(msg);
                        } else {
                            dlg.error = Some(msg);
                        }
                    }
                    Err(err) => {
                        dlg.error = Some(err.to_string().into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn add_alias(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        let name = self.alias_name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let id = self.details.profile.id;
        let version = self.details.profile.version;
        let platform = self.alias_platform.to_owned();
        let locale = current_locale(cx);

        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade
                .add_player_alias(
                    id,
                    PlayerAliasWrite {
                        platform,
                        name,
                        version,
                    },
                )
                .await
        }) else {
            return;
        };

        self.busy.set_busy_cx(true, cx);
        self.error = None;
        self.conflict = None;
        cx.notify();

        let parent = self.parent.clone();
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = write_task.await;
            let _ = this.update_in(cx, |dlg, window, cx| {
                dlg.busy.set_busy_cx(false, cx);
                match res {
                    Ok(Ok(updated)) => {
                        dlg.details = updated.clone();
                        dlg.alias_name_input
                            .update(cx, |inp, cx| inp.set_value("", window, cx));
                        dlg.saved_notice = true;
                        parent.update(cx, |ws, cx| ws.on_player_updated(updated, cx));
                    }
                    Ok(Err(err)) => {
                        let msg: SharedString = format_domain_error(locale, &err).into();
                        if is_revision_conflict(&err) {
                            dlg.conflict = Some(msg);
                        } else {
                            dlg.error = Some(msg);
                        }
                    }
                    Err(err) => {
                        dlg.error = Some(err.to_string().into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn reload_after_conflict(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.details.profile.id;
        let locale = current_locale(cx);
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            facade.get_player_summary(id).await
        }) else {
            return;
        };

        self.busy.set_busy_cx(true, cx);
        cx.notify();

        let parent = self.parent.clone();
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read_task.await;
            let _ = this.update_in(cx, |dlg, window, cx| {
                dlg.busy.set_busy_cx(false, cx);
                match result {
                    Ok(Ok(fresh)) => {
                        dlg.reset_profile_inputs(&fresh, window, cx);
                        dlg.details = fresh.clone();
                        dlg.conflict = None;
                        dlg.error = None;
                        dlg.confirm_discard = false;
                        parent.update(cx, |ws, cx| ws.on_player_updated(fresh, cx));
                    }
                    Ok(Err(err)) => {
                        dlg.error = Some(format_domain_error(locale, &err).into());
                    }
                    Err(err) => dlg.error = Some(err.to_string().into()),
                }
                cx.notify();
            });
        }));
    }
}

impl Render for PlayerEditDialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let entity = cx.entity().clone();
        let is_busy = self.busy.is_busy_cx(cx);
        let alias_can_add = !is_busy && !self.alias_name_input.read(cx).value().trim().is_empty();

        let platform_bar = ChoiceGroup::new("player-alias-platform")
            .flex_none()
            .selected_index(
                PLAYER_ALIAS_PLATFORMS
                    .iter()
                    .position(|&id| id == self.alias_platform),
            )
            .children(
                PLAYER_ALIAS_PLATFORMS
                    .iter()
                    .map(|id| super::alias_platform_label(locale, id)),
            )
            .disabled(is_busy)
            .on_change(cx.listener(|dlg, &index: &usize, _, cx| {
                dlg.alias_platform = PLAYER_ALIAS_PLATFORMS[index];
                cx.notify();
            }));

        let mut alias_chips = div().h_flex().gap(px(6.0)).flex_wrap();
        for (idx, alias) in self.details.aliases.iter().enumerate() {
            alias_chips = alias_chips.child(
                div()
                    .id(SharedString::from(format!("edit-alias-chip-{idx}")))
                    .h_flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface_alt)
                    .text_meta()
                    .child(div().text_color(p.text).child(alias.name.clone()))
                    .child(div().text_color(p.muted).child(format!(
                        "({})",
                        super::alias_platform_label(locale, &alias.platform)
                    ))),
            );
        }

        let busy = self.busy.is_busy_cx(cx);
        let add_ent = entity.clone();
        let reload_ent = entity.clone();
        let keep_ent = entity.clone();
        let label = |key| I18n::t(locale, "player-directory", key);
        let field = |key| {
            div()
                .v_flex()
                .gap(px(4.0))
                .flex_1()
                .min_w_0()
                .child(div().text_label().text_color(p.muted).child(label(key)))
        };
        let country = searchable_select(
            "player-edit-country",
            country_options(locale),
            Some(
                self.country_code
                    .as_deref()
                    .and_then(country_for_code)
                    .map_or("", |c| c.alpha3),
            ),
            |dialog: &mut Self, code, _, cx| {
                dialog.country_code = (!code.is_empty()).then(|| code.to_owned());
                dialog.draft_changed(cx);
            },
            window,
            cx,
        )
        .accessibility_label(label("country"))
        .search_placeholder(label("countrySearch"))
        .highlight_matches(true)
        .disabled(busy);

        div()
            .v_flex()
            .gap(px(12.0))
            .child(
                dialog_section_card(label("profile"), None, p)
                    .child(
                        div()
                            .h_flex()
                            .items_start()
                            .gap(px(10.0))
                            .child(
                                field("first").child(Input::new(&self.first_input).disabled(busy)),
                            )
                            .child(
                                field("last").child(Input::new(&self.last_input).disabled(busy)),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_start()
                            .gap(px(10.0))
                            .child(
                                field("country")
                                    .w(gpui_kit::relative(0.5))
                                    .flex_none()
                                    .child(country),
                            )
                            .child(
                                field("birthYear").child(
                                    Input::new(&self.birth_year_input)
                                        .accessibility_id("player-edit-birth-year")
                                        .aria_label(label("birthYear"))
                                        .disabled(busy),
                                ),
                            )
                            .child(
                                field("profilePr").child(
                                    Input::new(&self.pr_input)
                                        .accessibility_id("player-edit-pr")
                                        .aria_label(label("profilePr"))
                                        .disabled(busy),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_start()
                            .gap(px(10.0))
                            .child(
                                field("comment").child(
                                    Textarea::new(&self.comment_input)
                                        .accessibility_id("player-edit-comment")
                                        .aria_label(label("comment"))
                                        .disabled(busy),
                                ),
                            )
                            .child(
                                field("tags").child(
                                    Textarea::new(&self.tags_input)
                                        .accessibility_id("player-edit-tags")
                                        .aria_label(label("tags"))
                                        .disabled(busy),
                                ),
                            ),
                    ),
            )
            // Aliases section
            .child(
                dialog_section_card(
                    I18n::t(locale, "player-directory", "aliases"),
                    Some(SharedString::from(self.details.aliases.len().to_string())),
                    p,
                )
                .when(!self.details.aliases.is_empty(), |card| {
                    card.child(alias_chips)
                })
                .child(div().text_meta().text_color(p.muted).child(I18n::t(
                    locale,
                    "player-directory",
                    "source",
                )))
                .child(platform_bar)
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&self.alias_name_input).disabled(busy)),
                        )
                        .child(
                            ActionButton::new("player-edit-add-alias")
                                .icon(ActionIconName::Add)
                                .label(I18n::t(locale, "player-directory", "add"))
                                .disabled(!alias_can_add)
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    add_ent.update(cx, |dlg, cx| dlg.add_alias(window, cx));
                                }),
                        ),
                ),
            )
            .when(self.saved_notice, |this| {
                this.child(
                    StatusBanner::new(
                        "player-edit-saved",
                        BannerKind::Success,
                        I18n::t(locale, "player-directory", "saved"),
                    )
                    .palette(p),
                )
            })
            .when_some(self.conflict.clone(), |this, msg| {
                this.child(
                    StatusBanner::new("player-edit-conflict", BannerKind::Warning, msg)
                        .palette(p)
                        .on_retry(
                            I18n::t(locale, "player-directory", "reload"),
                            move |_, window, cx| {
                                reload_ent
                                    .update(cx, |dlg, cx| dlg.reload_after_conflict(window, cx));
                            },
                        ),
                )
            })
            .when_some(self.error.clone(), |this, msg| {
                this.child(
                    StatusBanner::new("player-edit-error", BannerKind::Error, msg).palette(p),
                )
            })
            .when(self.confirm_discard, |this| {
                this.child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .p(px(10.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(p.warning_text)
                        .bg(p.warning_bg)
                        .child(div().text_label().text_color(p.warning_text).child(I18n::t(
                            locale,
                            "player-directory",
                            "discardQuestion",
                        )))
                        .child(
                            div()
                                .h_flex()
                                .gap(px(6.0))
                                .child(
                                    ActionButton::new("player-edit-keep")
                                        .label(I18n::t(locale, "player-directory", "keepEditing"))
                                        .palette(p)
                                        .on_click(move |_, _, cx| {
                                            keep_ent.update(cx, |dlg, cx| {
                                                dlg.confirm_discard = false;
                                                cx.notify();
                                            });
                                        }),
                                )
                                .child(
                                    ActionButton::new("player-edit-discard")
                                        .label(I18n::t(locale, "player-directory", "discard"))
                                        .danger()
                                        .palette(p)
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                ),
                        ),
                )
            })
    }
}

pub fn open_edit_player_dialog(
    details: PlayerDetails,
    parent: Entity<PlayersWorkspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let locale = current_locale(cx);
    let busy = ModalBusyLock::new_entity(false, cx);
    let title = format!(
        "{}: {}",
        I18n::t(locale, "player-directory", "edit"),
        details.profile.display_name
    );
    let dlg = cx.new(|cx| PlayerEditDialogView::new(details, busy.clone(), parent, window, cx));
    let body_dlg = dlg.clone();
    let close_req_dlg = dlg.clone();
    let footer_dlg = dlg;

    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(title)
            .size(ModalSize::Wide)
            .overlay_closable(false)
            .on_request_close(std::rc::Rc::new(move |_, window, cx| {
                close_req_dlg.update(cx, |d, cx| d.request_close(window, cx));
            }))
            .busy_lock(busy),
        move |_: &mut Window, _: &mut App| body_dlg.clone().into_any_element(),
        Some(move |_: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            let loc = current_locale(cx);
            let is_busy = footer_dlg.read(cx).busy.is_busy_cx(cx);
            let close_dlg = footer_dlg.clone();
            let save_dlg = footer_dlg.clone();
            div()
                .h_flex()
                .gap(px(8.0))
                .child(
                    ActionButton::new("player-edit-close")
                        .icon(ActionIconName::Close)
                        .label(I18n::t(loc, "library", "cancel"))
                        .disabled(is_busy)
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            close_dlg.update(cx, |d, cx| d.request_close(window, cx));
                        }),
                )
                .child(
                    ActionButton::new("player-edit-save")
                        .icon(ActionIconName::Save)
                        .label(I18n::t(loc, "player-directory", "save"))
                        .primary()
                        .disabled(is_busy)
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            save_dlg.update(cx, |d, cx| d.save_profile(window, cx));
                        }),
                )
                .into_any_element()
        }),
        None,
    );
}

// ---------------------------------------------------------------------------
// Merge Players Dialog
// ---------------------------------------------------------------------------

struct PlayerMergeDialogView {
    target: PlayerDetails,
    search_input: Entity<InputState>,
    candidates: Vec<PlayerSearchHit>,
    selected_source: Option<PlayerSearchHit>,
    preview: Option<neondojo::player_directory::PlayerMergePreview>,
    preview_task: Option<Task<()>>,
    loading: bool,
    conflict: Option<SharedString>,
    error: Option<SharedString>,
    busy: ModalBusyLock,
    parent: Entity<PlayersWorkspace>,
    _sub: Subscription,
    _search_task: Option<Task<()>>,
    _action_task: Option<Task<()>>,
}

impl PlayerMergeDialogView {
    fn new(
        target: PlayerDetails,
        busy: ModalBusyLock,
        parent: Entity<PlayersWorkspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = current_locale(cx);
        let seed = merge_search_seed(&target.profile.display_name);
        let search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(seed)
                .placeholder(I18n::t(locale, "player-directory", "searchHint"))
        });
        let sub = cx.subscribe(&search_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.search_candidates(cx);
            }
        });
        let mut dlg = Self {
            target,
            search_input,
            candidates: Vec::new(),
            selected_source: None,
            preview: None,
            preview_task: None,
            loading: false,
            conflict: None,
            error: None,
            busy,
            parent,
            _sub: sub,
            _search_task: None,
            _action_task: None,
        };
        dlg.search_candidates(cx);
        dlg
    }

    fn preview_merge(&mut self, hit: PlayerSearchHit, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) || self.loading {
            return;
        }
        let target = self.target.profile.id;
        let source = hit.profile.id;
        let locale = current_locale(cx);
        self.selected_source = Some(hit);
        self.preview = None;
        self.error = None;
        self.conflict = None;
        let Some(read) = spawn_facade_read(cx, move |facade| async move {
            facade.preview_player_merge(target, source).await
        }) else {
            return;
        };
        self.preview_task = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |dlg, cx| {
                if dlg.selected_source.as_ref().map(|s| s.profile.id) != Some(source) {
                    return;
                }
                dlg.preview_task = None;
                match result {
                    Ok(Ok(preview))
                        if preview.target.profile.version == dlg.target.profile.version
                            && dlg.selected_source.as_ref().is_some_and(|s| {
                                s.profile.version == preview.source.profile.version
                            }) =>
                    {
                        dlg.preview = Some(preview);
                    }
                    Ok(Ok(_)) => {
                        dlg.conflict =
                            Some(I18n::t(locale, "player-directory", "mergeChanged").into())
                    }
                    Ok(Err(err)) => dlg.error = Some(format_domain_error(locale, &err).into()),
                    Err(err) => dlg.error = Some(err.to_string().into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn search_candidates(&mut self, cx: &mut Context<Self>) {
        self.preview_task = None;
        self.preview = None;
        self.selected_source = None;
        self.error = None;
        let q_raw = self.search_input.read(cx).value().trim().to_string();
        let query = PlayerQuery {
            q: (!q_raw.is_empty()).then_some(q_raw),
            after: None,
            sort: PlayerSort::Matches,
            direction: Some(PlayerSortDirection::Desc),
            exclude_id: Some(self.target.profile.id),
            page: Some(1),
            limit: None,
        };
        let locale = current_locale(cx);
        let Some(read_task) =
            spawn_facade_read(
                cx,
                move |facade| async move { facade.list_players(query).await },
            )
        else {
            return;
        };
        self.loading = true;
        cx.notify();

        self._search_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read_task.await);
            let _ = this.update(cx, |dlg, cx| {
                dlg.loading = false;
                match res {
                    Ok(page) => {
                        dlg.candidates = page.items;
                    }
                    Err(err) => {
                        dlg.error = Some(err.into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn can_merge(&self, cx: &App) -> bool {
        !self.busy.is_busy_cx(cx)
            && !self.loading
            && self.preview.is_some()
            && self.conflict.is_none()
    }

    fn execute_merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_merge(cx) {
            return;
        }
        let Some(preview) = &self.preview else {
            return;
        };
        let source_id = preview.source.profile.id;
        let preview = preview.clone();
        let locale = current_locale(cx);
        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade.confirm_player_merge(preview).await
        }) else {
            return;
        };
        self.busy.set_busy_cx(true, cx);
        self.conflict = None;
        self.error = None;
        cx.notify();

        let parent = self.parent.clone();
        self._action_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = write_task.await;
            let _ = this.update_in(cx, |dlg, window, cx| {
                dlg.busy.set_busy_cx(false, cx);
                match res {
                    Ok(Ok(merged)) => {
                        parent.update(cx, |ws, cx| ws.on_player_merged(source_id, merged, cx));
                        window.close_dialog(cx);
                    }
                    Ok(Err(err)) => {
                        let msg: SharedString = format_domain_error(locale, &err).into();
                        if is_revision_conflict(&err) {
                            dlg.conflict = Some(msg);
                        } else {
                            dlg.error = Some(msg);
                        }
                        cx.notify();
                    }
                    Err(err) => {
                        dlg.error = Some(err.to_string().into());
                        cx.notify();
                    }
                }
            });
        }));
    }

    fn reload_after_conflict(&mut self, cx: &mut Context<Self>) {
        let id = self.target.profile.id;
        let locale = current_locale(cx);
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            facade.get_player_summary(id).await
        }) else {
            return;
        };
        self.busy.set_busy_cx(true, cx);
        cx.notify();

        self._action_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read_task.await);
            let _ = this.update(cx, |dlg, cx| {
                dlg.busy.set_busy_cx(false, cx);
                match res {
                    Ok(fresh) => {
                        dlg.target = fresh;
                        dlg.conflict = None;
                        dlg.error = None;
                        dlg.search_candidates(cx);
                    }
                    Err(err) => {
                        dlg.error = Some(err.into());
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl Render for PlayerMergeDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let entity = cx.entity().clone();
        let reload_ent = entity.clone();

        let mut list = div()
            .id("merge-candidates-list")
            .v_flex()
            .gap(px(4.0))
            .max_h(px(220.0))
            .overflow_y_scroll()
            .p(px(6.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface_alt);

        if self.loading && self.candidates.is_empty() {
            list = list.child(
                div()
                    .p(px(8.0))
                    .text_meta()
                    .text_color(p.muted)
                    .child(I18n::t(locale, "player-directory", "loading")),
            );
        } else if self.candidates.is_empty() {
            list = list.child(
                div()
                    .p(px(8.0))
                    .text_meta()
                    .text_color(p.muted)
                    .child(I18n::t(locale, "player-directory", "empty")),
            );
        } else {
            for hit in &self.candidates {
                let selected = self
                    .selected_source
                    .as_ref()
                    .is_some_and(|s| s.profile.id == hit.profile.id);
                let hit_clone = hit.clone();
                let ent = entity.clone();
                list = list.child(
                    gpui_kit::base::Button::new(SharedString::from(format!(
                        "merge-cand-{}",
                        hit.profile.id
                    )))
                    .aria_selected(selected)
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .bg(if selected { p.selected } else { p.surface })
                    .border_1()
                    .border_color(if selected { p.accent } else { p.border })
                    .on_click(move |_, _, cx| {
                        let chosen = hit_clone.clone();
                        ent.update(cx, |dlg, cx| {
                            dlg.preview_merge(chosen, cx);
                        });
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_label()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text)
                            .v_flex()
                            .child(hit.profile.display_name.clone())
                            .when_some(
                                super::directory::hit_context(hit, locale),
                                |row, context| {
                                    row.child(div().text_meta().text_color(p.muted).child(context))
                                },
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_meta()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(format!(
                                "{} {}",
                                format_int(locale, hit.profile.match_count),
                                I18n::t(locale, "player-directory", "matches")
                            )),
                    ),
                );
            }
        }

        let busy = self.busy.is_busy_cx(cx);
        let has_query = !self.search_input.read(cx).value().trim().is_empty();
        div()
            .v_flex()
            .gap(px(12.0))
            .child(div().text_body().text_color(p.muted).child(I18n::t(
                locale,
                "player-directory",
                "mergeHint",
            )))
            .child(
                div()
                    .h_flex()
                    .items_stretch()
                    .gap(px(8.0))
                    .child(
                        div()
                            .v_flex()
                            .gap(px(4.0))
                            .flex_1()
                            .min_w_0()
                            .p(px(10.0))
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(p.accent)
                            .bg(p.selected)
                            .child(div().text_meta().text_color(p.muted).child(I18n::t(
                                locale,
                                "player-directory",
                                "mergeTarget",
                            )))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_label()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(self.target.profile.display_name.clone()),
                            )
                            .child(div().text_meta().tabular_nums().text_color(p.muted).child(
                                format!(
                                    "{} {}",
                                    format_int(locale, self.target.profile.match_count),
                                    I18n::t(locale, "player-directory", "matches")
                                ),
                            )),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .flex_shrink_0()
                            .text_panel()
                            .text_color(p.muted)
                            .child("←"),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap(px(4.0))
                            .flex_1()
                            .min_w_0()
                            .p(px(10.0))
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.surface_alt)
                            .child(div().text_meta().text_color(p.muted).child(I18n::t(
                                locale,
                                "player-directory",
                                "mergeSource",
                            )))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_label()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(
                                        self.selected_source
                                            .as_ref()
                                            .map(|s| s.profile.display_name.clone())
                                            .unwrap_or_else(|| {
                                                I18n::t(locale, "player-directory", "choose")
                                                    .to_string()
                                            }),
                                    ),
                            )
                            .when_some(self.selected_source.as_ref(), |this, s| {
                                this.child(
                                    div().text_meta().tabular_nums().text_color(p.muted).child(
                                        format!(
                                            "{} {}",
                                            format_int(locale, s.profile.match_count),
                                            I18n::t(locale, "player-directory", "matches")
                                        ),
                                    ),
                                )
                            }),
                    ),
            )
            .when(self.preview_task.is_some(), |body| {
                body.child(div().text_meta().text_color(p.muted).child(I18n::t(
                    locale,
                    "player-directory",
                    "loading",
                )))
            })
            .when_some(self.preview.as_ref(), |body, preview| {
                body.child(super::directory::render_merge_preview(preview, locale, p))
            })
            .when(self.preview.is_none(), |body| {
                body.child(div().text_meta().text_color(p.muted).child(I18n::t(
                    locale,
                    "player-directory",
                    "mergeAlternative",
                )))
            })
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.search_input).disabled(busy)),
                    )
                    .when(has_query, |row| {
                        row.child(
                            ActionButton::new("player-merge-clear-search")
                                .icon(ActionIconName::Clear)
                                .tooltip(I18n::t(locale, "position-editor", "remove"))
                                .palette(p)
                                .disabled(busy)
                                .on_click(cx.listener(|dlg, _, window, cx| {
                                    dlg.search_input
                                        .update(cx, |input, cx| input.set_value("", window, cx));
                                })),
                        )
                    }),
            )
            .child(list)
            .when_some(self.conflict.clone(), |this, msg| {
                this.child(
                    StatusBanner::new("player-merge-conflict", BannerKind::Warning, msg)
                        .palette(p)
                        .on_retry(
                            I18n::t(locale, "player-directory", "reload"),
                            move |_, _, cx| {
                                reload_ent.update(cx, |dlg, cx| dlg.reload_after_conflict(cx));
                            },
                        ),
                )
            })
            .when_some(self.error.clone(), |this, msg| {
                this.child(
                    StatusBanner::new("player-merge-error", BannerKind::Error, msg).palette(p),
                )
            })
    }
}

pub fn open_merge_player_dialog(
    target: PlayerDetails,
    parent: Entity<PlayersWorkspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let locale = current_locale(cx);
    let busy = ModalBusyLock::new_entity(false, cx);
    let title = format!(
        "{}: {}",
        I18n::t(locale, "player-directory", "mergeWith"),
        target.profile.display_name
    );
    let dlg = cx.new(|cx| PlayerMergeDialogView::new(target, busy.clone(), parent, window, cx));
    let body_dlg = dlg.clone();
    let footer_dlg = dlg;

    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(title)
            .size(ModalSize::Wide)
            .busy_lock(busy),
        move |_: &mut Window, _: &mut App| body_dlg.clone().into_any_element(),
        Some(move |_: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            let loc = current_locale(cx);
            let state = footer_dlg.read(cx);
            let can_merge = state.can_merge(cx);
            let is_busy = state.busy.is_busy_cx(cx);
            let exec_dlg = footer_dlg.clone();
            div()
                .h_flex()
                .gap(px(8.0))
                .child(
                    ActionButton::new("player-merge-cancel")
                        .icon(ActionIconName::Cancel)
                        .label(I18n::t(loc, "library", "cancel"))
                        .disabled(is_busy)
                        .palette(p)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    ActionButton::new("player-merge-confirm")
                        .icon(ActionIconName::Merge)
                        .label(I18n::t(loc, "player-directory", "merge"))
                        .danger_solid()
                        .disabled(!can_merge)
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            exec_dlg.update(cx, |d, cx| d.execute_merge(window, cx));
                        }),
                )
                .into_any_element()
        }),
        None,
    );
}

// ---------------------------------------------------------------------------
// Virtual Profile Create / Rename Dialog
// ---------------------------------------------------------------------------

enum VirtualNameMode {
    Create,
    Rename {
        id: Uuid,
        version: i64,
        original: String,
    },
}

struct VirtualProfileNameDialogView {
    mode: VirtualNameMode,
    name_input: Entity<InputState>,
    confirm_discard: bool,
    conflict: Option<SharedString>,
    error: Option<SharedString>,
    busy: ModalBusyLock,
    parent: Entity<PlayersWorkspace>,
    _sub: Subscription,
    _task: Option<Task<()>>,
}

impl VirtualProfileNameDialogView {
    fn new(
        mode: VirtualNameMode,
        busy: ModalBusyLock,
        parent: Entity<PlayersWorkspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = current_locale(cx);
        let initial = match &mode {
            VirtualNameMode::Create => String::new(),
            VirtualNameMode::Rename { original, .. } => original.clone(),
        };
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(initial)
                .placeholder(I18n::t(locale, "virtual-player", "name"))
        });
        let sub = cx.subscribe(&name_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.confirm_discard = false;
                cx.notify();
            }
        });
        Self {
            mode,
            name_input,
            confirm_discard: false,
            conflict: None,
            error: None,
            busy,
            parent,
            _sub: sub,
            _task: None,
        }
    }

    fn is_dirty(&self, cx: &App) -> bool {
        let val = self.name_input.read(cx).value().trim().to_string();
        match &self.mode {
            VirtualNameMode::Create => !val.is_empty(),
            VirtualNameMode::Rename { original, .. } => val != original.trim(),
        }
    }

    fn can_submit(&self, cx: &App) -> bool {
        !self.busy.is_busy_cx(cx) && !self.name_input.read(cx).value().trim().is_empty()
    }

    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        if self.is_dirty(cx) && !self.confirm_discard {
            self.confirm_discard = true;
            cx.notify();
            return;
        }
        window.close_dialog(cx);
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_submit(cx) {
            return;
        }
        let name = self.name_input.read(cx).value().trim().to_string();
        let locale = current_locale(cx);
        let rename_target = match &self.mode {
            VirtualNameMode::Create => None,
            VirtualNameMode::Rename { id, version, .. } => Some((*id, *version)),
        };

        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            match rename_target {
                None => facade.create_virtual_profile(name).await,
                Some((id, version)) => facade.update_virtual_profile(id, name, version).await,
            }
        }) else {
            return;
        };

        self.busy.set_busy_cx(true, cx);
        self.error = None;
        self.conflict = None;
        self.confirm_discard = false;
        cx.notify();

        let parent = self.parent.clone();
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = write_task.await;
            let _ = this.update_in(cx, |dlg, window, cx| {
                dlg.busy.set_busy_cx(false, cx);
                match res {
                    Ok(Ok(details)) => {
                        parent.update(cx, |ws, cx| ws.on_virtual_profile_saved(details, cx));
                        window.close_dialog(cx);
                    }
                    Ok(Err(err)) => {
                        let msg: SharedString = format_domain_error(locale, &err).into();
                        if matches!(dlg.mode, VirtualNameMode::Rename { .. })
                            && is_revision_conflict(&err)
                        {
                            dlg.conflict = Some(msg);
                        } else {
                            dlg.error = Some(msg);
                        }
                        cx.notify();
                    }
                    Err(err) => {
                        dlg.error = Some(err.to_string().into());
                        cx.notify();
                    }
                }
            });
        }));
    }

    fn reload_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let VirtualNameMode::Rename { id, .. } = self.mode else {
            return;
        };
        let locale = current_locale(cx);
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            facade.get_virtual_profile(id).await
        }) else {
            return;
        };
        self.busy.set_busy_cx(true, cx);
        cx.notify();

        let parent = self.parent.clone();
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = format_facade_task_result(locale, read_task.await);
            let _ = this.update_in(cx, |dlg, window, cx| {
                dlg.busy.set_busy_cx(false, cx);
                match res {
                    Ok(fresh) => {
                        let fresh_name = fresh.profile.name.clone();
                        dlg.mode = VirtualNameMode::Rename {
                            id: fresh.profile.id,
                            version: fresh.profile.version,
                            original: fresh_name.clone(),
                        };
                        dlg.name_input
                            .update(cx, |inp, cx| inp.set_value(fresh_name, window, cx));
                        dlg.conflict = None;
                        dlg.error = None;
                        parent.update(cx, |ws, cx| ws.on_virtual_profile_saved(fresh, cx));
                    }
                    Err(err) => {
                        dlg.error = Some(err.into());
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl Render for VirtualProfileNameDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let entity = cx.entity().clone();
        let reload_ent = entity.clone();
        let keep_ent = entity.clone();

        let busy = self.busy.is_busy_cx(cx);
        div()
            .v_flex()
            .gap(px(10.0))
            .child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .child(div().text_label().text_color(p.muted).child(I18n::t(
                        locale,
                        "virtual-player",
                        "name",
                    )))
                    .child(Input::new(&self.name_input).disabled(busy)),
            )
            .when_some(self.conflict.clone(), |this, msg| {
                this.child(
                    StatusBanner::new("vp-name-conflict", BannerKind::Warning, msg)
                        .palette(p)
                        .on_retry(
                            I18n::t(locale, "player-directory", "reload"),
                            move |_, window, cx| {
                                reload_ent.update(cx, |d, cx| d.reload_rename(window, cx));
                            },
                        ),
                )
            })
            .when_some(self.error.clone(), |this, msg| {
                this.child(StatusBanner::new("vp-name-error", BannerKind::Error, msg).palette(p))
            })
            .when(self.confirm_discard, |this| {
                this.child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .p(px(10.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(p.warning_text)
                        .bg(p.warning_bg)
                        .child(div().text_label().text_color(p.warning_text).child(I18n::t(
                            locale,
                            "player-directory",
                            "discardQuestion",
                        )))
                        .child(
                            div()
                                .h_flex()
                                .gap(px(6.0))
                                .child(
                                    ActionButton::new("vp-name-keep")
                                        .label(I18n::t(locale, "player-directory", "keepEditing"))
                                        .palette(p)
                                        .on_click(move |_, _, cx| {
                                            keep_ent.update(cx, |d, cx| {
                                                d.confirm_discard = false;
                                                cx.notify();
                                            });
                                        }),
                                )
                                .child(
                                    ActionButton::new("vp-name-discard")
                                        .label(I18n::t(locale, "player-directory", "discard"))
                                        .danger()
                                        .palette(p)
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                ),
                        ),
                )
            })
    }
}

pub fn open_create_virtual_profile_dialog(
    parent: Entity<PlayersWorkspace>,
    window: &mut Window,
    cx: &mut App,
) {
    open_virtual_name_dialog(VirtualNameMode::Create, parent, window, cx);
}

pub fn open_rename_virtual_profile_dialog(
    details: &VirtualPlayerDetails,
    parent: Entity<PlayersWorkspace>,
    window: &mut Window,
    cx: &mut App,
) {
    open_virtual_name_dialog(
        VirtualNameMode::Rename {
            id: details.profile.id,
            version: details.profile.version,
            original: details.profile.name.clone(),
        },
        parent,
        window,
        cx,
    );
}

fn open_virtual_name_dialog(
    mode: VirtualNameMode,
    parent: Entity<PlayersWorkspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let locale = current_locale(cx);
    let is_create = matches!(mode, VirtualNameMode::Create);
    let title = I18n::t(
        locale,
        "virtual-player",
        if is_create {
            "createTitle"
        } else {
            "renameTitle"
        },
    );
    let busy = ModalBusyLock::new_entity(false, cx);
    let dlg =
        cx.new(|cx| VirtualProfileNameDialogView::new(mode, busy.clone(), parent, window, cx));
    let body_dlg = dlg.clone();
    let close_req_dlg = dlg.clone();
    let confirm_dlg = dlg.clone();
    let footer_dlg = dlg;

    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(title)
            .size(ModalSize::Compact)
            .overlay_closable(false)
            .on_request_close(std::rc::Rc::new(move |_, window, cx| {
                close_req_dlg.update(cx, |d, cx| d.request_close(window, cx));
            }))
            .on_confirm(std::rc::Rc::new(move |_, window, cx| {
                confirm_dlg.update(cx, |d, cx| {
                    if d.can_submit(cx) {
                        d.submit(window, cx);
                    }
                });
                false
            }))
            .busy_lock(busy),
        move |_: &mut Window, _: &mut App| body_dlg.clone().into_any_element(),
        Some(move |_: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            let loc = current_locale(cx);
            let can_submit = footer_dlg.read(cx).can_submit(cx);
            let is_busy = footer_dlg.read(cx).busy.is_busy_cx(cx);
            let close_dlg = footer_dlg.clone();
            let save_dlg = footer_dlg.clone();
            div()
                .h_flex()
                .gap(px(8.0))
                .child(
                    ActionButton::new("vp-name-cancel")
                        .icon(ActionIconName::Cancel)
                        .label(I18n::t(loc, "library", "cancel"))
                        .disabled(is_busy)
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            close_dlg.update(cx, |d, cx| d.request_close(window, cx));
                        }),
                )
                .child(
                    ActionButton::new("vp-name-submit")
                        .icon(if is_create {
                            ActionIconName::Add
                        } else {
                            ActionIconName::Save
                        })
                        .label(I18n::t(
                            loc,
                            "virtual-player",
                            if is_create { "createAction" } else { "save" },
                        ))
                        .primary()
                        .disabled(!can_submit)
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            save_dlg.update(cx, |d, cx| d.submit(window, cx));
                        }),
                )
                .into_any_element()
        }),
        None,
    );
}

// ---------------------------------------------------------------------------
// Virtual Profile Add Member Dialog
// ---------------------------------------------------------------------------

struct VirtualProfileMemberDialogView {
    details: VirtualPlayerDetails,
    search_input: Entity<InputState>,
    candidates: Vec<PlayerSearchHit>,
    loading: bool,
    conflict: Option<SharedString>,
    error: Option<SharedString>,
    busy: ModalBusyLock,
    parent: Entity<PlayersWorkspace>,
    _sub: Subscription,
    _search_task: Option<Task<()>>,
    _action_task: Option<Task<()>>,
}

impl VirtualProfileMemberDialogView {
    fn new(
        details: VirtualPlayerDetails,
        busy: ModalBusyLock,
        parent: Entity<PlayersWorkspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = current_locale(cx);
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(I18n::t(
                locale,
                "virtual-player",
                "memberSearch",
            ))
        });
        let sub = cx.subscribe(&search_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.search_candidates(cx);
            }
        });
        let mut dlg = Self {
            details,
            search_input,
            candidates: Vec::new(),
            loading: false,
            conflict: None,
            error: None,
            busy,
            parent,
            _sub: sub,
            _search_task: None,
            _action_task: None,
        };
        dlg.search_candidates(cx);
        dlg
    }

    fn search_candidates(&mut self, cx: &mut Context<Self>) {
        let q_raw = self.search_input.read(cx).value().trim().to_string();
        let query = PlayerQuery {
            q: (!q_raw.is_empty()).then_some(q_raw),
            after: None,
            sort: PlayerSort::Matches,
            direction: Some(PlayerSortDirection::Desc),
            exclude_id: None,
            page: Some(1),
            limit: None,
        };
        let locale = current_locale(cx);
        let Some(read_task) =
            spawn_facade_read(
                cx,
                move |facade| async move { facade.list_players(query).await },
            )
        else {
            return;
        };
        self.loading = true;
        cx.notify();

        self._search_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read_task.await);
            let _ = this.update(cx, |dlg, cx| {
                dlg.loading = false;
                match res {
                    Ok(page) => dlg.candidates = page.items,
                    Err(err) => dlg.error = Some(err.into()),
                }
                cx.notify();
            });
        }));
    }

    fn add_member(&mut self, profile_id: Uuid, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        let vp_id = self.details.profile.id;
        let version = self.details.profile.version;
        let locale = current_locale(cx);
        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade.add_virtual_member(vp_id, profile_id, version).await
        }) else {
            return;
        };
        self.busy.set_busy_cx(true, cx);
        self.error = None;
        self.conflict = None;
        cx.notify();

        let parent = self.parent.clone();
        self._action_task = Some(cx.spawn(async move |this, cx| {
            let res = write_task.await;
            let _ = this.update(cx, |dlg, cx| {
                dlg.busy.set_busy_cx(false, cx);
                match res {
                    Ok(Ok(updated)) => {
                        dlg.details = updated.clone();
                        parent.update(cx, |ws, cx| ws.on_virtual_profile_saved(updated, cx));
                        dlg.search_candidates(cx);
                    }
                    Ok(Err(err)) => {
                        let msg: SharedString = format_domain_error(locale, &err).into();
                        if is_revision_conflict(&err) {
                            dlg.conflict = Some(msg);
                        } else {
                            dlg.error = Some(msg);
                        }
                    }
                    Err(err) => {
                        dlg.error = Some(err.to_string().into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn reload_after_conflict(&mut self, cx: &mut Context<Self>) {
        let vp_id = self.details.profile.id;
        let locale = current_locale(cx);
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            facade.get_virtual_profile(vp_id).await
        }) else {
            return;
        };
        self.busy.set_busy_cx(true, cx);
        cx.notify();

        let parent = self.parent.clone();
        self._action_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read_task.await);
            let _ = this.update(cx, |dlg, cx| {
                dlg.busy.set_busy_cx(false, cx);
                match res {
                    Ok(fresh) => {
                        dlg.details = fresh.clone();
                        dlg.conflict = None;
                        dlg.error = None;
                        parent.update(cx, |ws, cx| ws.on_virtual_profile_saved(fresh, cx));
                        dlg.search_candidates(cx);
                    }
                    Err(err) => {
                        dlg.error = Some(err.into());
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl Render for VirtualProfileMemberDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let entity = cx.entity().clone();
        let reload_ent = entity.clone();
        let vp_id = self.details.profile.id;
        let is_busy = self.busy.is_busy_cx(cx);

        let mut list = div()
            .id("vp-add-member-list")
            .v_flex()
            .gap(px(4.0))
            .max_h(px(260.0))
            .overflow_y_scroll()
            .p(px(6.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface_alt);

        if self.loading && self.candidates.is_empty() {
            list = list.child(
                div()
                    .p(px(8.0))
                    .text_meta()
                    .text_color(p.muted)
                    .child(I18n::t(locale, "player-directory", "loading")),
            );
        } else if self.candidates.is_empty() {
            list = list.child(
                div()
                    .p(px(8.0))
                    .text_meta()
                    .text_color(p.muted)
                    .child(I18n::t(locale, "player-directory", "empty")),
            );
        } else {
            for hit in &self.candidates {
                let pid = hit.profile.id;
                let already_here = self.details.members.iter().any(|m| m.id == pid)
                    || hit
                        .profile
                        .virtual_profile
                        .as_ref()
                        .is_some_and(|v| v.id == vp_id);
                let other_group = hit
                    .profile
                    .virtual_profile
                    .as_ref()
                    .filter(|v| v.id != vp_id);
                let ent = entity.clone();

                let right_slot = if already_here {
                    div()
                        .text_meta()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "virtual-player", "alreadyMember"))
                        .into_any_element()
                } else if let Some(other) = other_group {
                    div()
                        .text_meta()
                        .text_color(p.warning_text)
                        .child(I18n::format(
                            locale,
                            "virtual-player",
                            "otherGroup",
                            &[("name", Param::from(other.name.as_str()))],
                        ))
                        .into_any_element()
                } else {
                    ActionButton::new(SharedString::from(format!("vp-member-add-{pid}")))
                        .icon(ActionIconName::Add)
                        .label(I18n::t(locale, "virtual-player", "add"))
                        .disabled(is_busy)
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |dlg, cx| dlg.add_member(pid, cx));
                        })
                        .into_any_element()
                };

                list = list.child(
                    div()
                        .id(SharedString::from(format!("vp-cand-{pid}")))
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.surface)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .v_flex()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_label()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.text)
                                        .child(hit.profile.display_name.clone()),
                                )
                                .when_some(
                                    super::directory::hit_context(hit, locale),
                                    |row, context| {
                                        row.child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "vp-cand-context-{pid}"
                                                )))
                                                .test_support()
                                                .role(Role::Label)
                                                .aria_label(context.clone())
                                                .text_meta()
                                                .text_color(p.muted)
                                                .child(context),
                                        )
                                    },
                                )
                                .child(div().text_meta().tabular_nums().text_color(p.muted).child(
                                    format!(
                                        "{} {}",
                                        format_int(locale, hit.profile.match_count),
                                        I18n::t(locale, "player-directory", "matches")
                                    ),
                                )),
                        )
                        .child(div().flex_shrink_0().child(right_slot)),
                );
            }
        }

        let busy = self.busy.is_busy_cx(cx);
        let has_query = !self.search_input.read(cx).value().trim().is_empty();
        div()
            .v_flex()
            .gap(px(10.0))
            .child(div().text_body().text_color(p.muted).child(I18n::t(
                locale,
                "virtual-player",
                "addMemberHint",
            )))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.search_input).disabled(busy)),
                    )
                    .when(has_query, |row| {
                        row.child(
                            ActionButton::new("vp-member-clear-search")
                                .icon(ActionIconName::Clear)
                                .tooltip(I18n::t(locale, "position-editor", "remove"))
                                .palette(p)
                                .disabled(busy)
                                .on_click(cx.listener(|dlg, _, window, cx| {
                                    dlg.search_input
                                        .update(cx, |input, cx| input.set_value("", window, cx));
                                })),
                        )
                    }),
            )
            .child(list)
            .when_some(self.conflict.clone(), |this, msg| {
                this.child(
                    StatusBanner::new("vp-member-conflict", BannerKind::Warning, msg)
                        .palette(p)
                        .on_retry(
                            I18n::t(locale, "player-directory", "reload"),
                            move |_, _, cx| {
                                reload_ent.update(cx, |d, cx| d.reload_after_conflict(cx));
                            },
                        ),
                )
            })
            .when_some(self.error.clone(), |this, msg| {
                this.child(StatusBanner::new("vp-member-error", BannerKind::Error, msg).palette(p))
            })
    }
}

pub fn open_add_virtual_member_dialog(
    details: VirtualPlayerDetails,
    parent: Entity<PlayersWorkspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let locale = current_locale(cx);
    let busy = ModalBusyLock::new_entity(false, cx);
    let title = format!(
        "{}: {}",
        I18n::t(locale, "virtual-player", "addMemberTitle"),
        details.profile.name
    );
    let dlg =
        cx.new(|cx| VirtualProfileMemberDialogView::new(details, busy.clone(), parent, window, cx));
    let body_dlg = dlg.clone();
    let footer_dlg = dlg;

    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(title)
            .size(ModalSize::Standard)
            .busy_lock(busy),
        move |_: &mut Window, _: &mut App| body_dlg.clone().into_any_element(),
        Some(move |_: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            let loc = current_locale(cx);
            let is_busy = footer_dlg.read(cx).busy.is_busy_cx(cx);
            ActionButton::new("vp-member-done")
                .label(I18n::t(loc, "settings", "done"))
                .disabled(is_busy)
                .palette(p)
                .on_click(|_, window, cx| window.close_dialog(cx))
                .into_any_element()
        }),
        None,
    );
}

// ---------------------------------------------------------------------------
// Virtual Profile Delete Confirmation Dialog
// ---------------------------------------------------------------------------

struct VirtualProfileDeleteDialogView {
    id: Uuid,
    name: String,
    version: i64,
    conflict: Option<SharedString>,
    error: Option<SharedString>,
    busy: ModalBusyLock,
    parent: Entity<PlayersWorkspace>,
    _task: Option<Task<()>>,
}

impl VirtualProfileDeleteDialogView {
    fn new(
        details: &VirtualPlayerDetails,
        busy: ModalBusyLock,
        parent: Entity<PlayersWorkspace>,
    ) -> Self {
        Self {
            id: details.profile.id,
            name: details.profile.name.clone(),
            version: details.profile.version,
            conflict: None,
            error: None,
            busy,
            parent,
            _task: None,
        }
    }

    fn execute_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        let id = self.id;
        let version = self.version;
        let locale = current_locale(cx);
        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade.delete_virtual_profile(id, version).await
        }) else {
            return;
        };
        self.busy.set_busy_cx(true, cx);
        self.error = None;
        self.conflict = None;
        cx.notify();

        let parent = self.parent.clone();
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = write_task.await;
            let _ = this.update_in(cx, |dlg, window, cx| {
                dlg.busy.set_busy_cx(false, cx);
                match res {
                    Ok(Ok(())) => {
                        parent.update(cx, |ws, cx| ws.on_virtual_profile_deleted(id, cx));
                        window.close_dialog(cx);
                    }
                    Ok(Err(err)) => {
                        let msg: SharedString = format_domain_error(locale, &err).into();
                        if is_revision_conflict(&err) {
                            dlg.conflict = Some(msg);
                        } else {
                            dlg.error = Some(msg);
                        }
                        cx.notify();
                    }
                    Err(err) => {
                        dlg.error = Some(err.to_string().into());
                        cx.notify();
                    }
                }
            });
        }));
    }

    fn reload_after_conflict(&mut self, cx: &mut Context<Self>) {
        let id = self.id;
        let locale = current_locale(cx);
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            facade.get_virtual_profile(id).await
        }) else {
            return;
        };
        self.busy.set_busy_cx(true, cx);
        cx.notify();

        let parent = self.parent.clone();
        self._task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read_task.await);
            let _ = this.update(cx, |dlg, cx| {
                dlg.busy.set_busy_cx(false, cx);
                match res {
                    Ok(fresh) => {
                        dlg.version = fresh.profile.version;
                        dlg.name = fresh.profile.name.clone();
                        dlg.conflict = None;
                        dlg.error = None;
                        parent.update(cx, |ws, cx| ws.on_virtual_profile_saved(fresh, cx));
                    }
                    Err(err) => {
                        dlg.error = Some(err.into());
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl Render for VirtualProfileDeleteDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let reload_ent = cx.entity().clone();

        div()
            .v_flex()
            .gap(px(10.0))
            .child(
                dialog_card(p)
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(self.name.clone()),
                    )
                    .child(div().text_body().text_color(p.muted).child(I18n::t(
                        locale,
                        "virtual-player",
                        "deleteHint",
                    ))),
            )
            .when_some(self.conflict.clone(), |this, msg| {
                this.child(
                    StatusBanner::new("vp-delete-conflict", BannerKind::Warning, msg)
                        .palette(p)
                        .on_retry(
                            I18n::t(locale, "player-directory", "reload"),
                            move |_, _, cx| {
                                reload_ent.update(cx, |d, cx| d.reload_after_conflict(cx));
                            },
                        ),
                )
            })
            .when_some(self.error.clone(), |this, msg| {
                this.child(StatusBanner::new("vp-delete-error", BannerKind::Error, msg).palette(p))
            })
    }
}

pub fn open_delete_virtual_profile_dialog(
    details: &VirtualPlayerDetails,
    parent: Entity<PlayersWorkspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let locale = current_locale(cx);
    let busy = ModalBusyLock::new_entity(false, cx);
    let dlg = cx.new(|_| VirtualProfileDeleteDialogView::new(details, busy.clone(), parent));
    let body_dlg = dlg.clone();
    let footer_dlg = dlg;

    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(I18n::t(locale, "virtual-player", "deleteTitle"))
            .size(ModalSize::Compact)
            .busy_lock(busy),
        move |_: &mut Window, _: &mut App| body_dlg.clone().into_any_element(),
        Some(move |_: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            let loc = current_locale(cx);
            let is_busy = footer_dlg.read(cx).busy.is_busy_cx(cx);
            let exec_dlg = footer_dlg.clone();
            div()
                .h_flex()
                .gap(px(8.0))
                .child(
                    ActionButton::new("vp-delete-cancel")
                        .icon(ActionIconName::Cancel)
                        .label(I18n::t(loc, "library", "cancel"))
                        .disabled(is_busy)
                        .palette(p)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    ActionButton::new("vp-delete-confirm")
                        .icon(ActionIconName::Delete)
                        .label(I18n::t(loc, "virtual-player", "delete"))
                        .danger_solid()
                        .disabled(is_busy)
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            exec_dlg.update(cx, |d, cx| d.execute_delete(window, cx));
                        }),
                )
                .into_any_element()
        }),
        None,
    );
}

// ---------------------------------------------------------------------------
// Add Real Player to Virtual Profile Picker Dialog
// ---------------------------------------------------------------------------

struct AddPlayerToVirtualDialogView {
    profile_id: Uuid,
    profile_name: String,
    virtuals: Vec<VirtualPlayerProfile>,
    selected_vp_id: Option<Uuid>,
    error: Option<SharedString>,
    busy: ModalBusyLock,
    parent: Entity<PlayersWorkspace>,
    _task: Option<Task<()>>,
}

impl AddPlayerToVirtualDialogView {
    fn new(
        profile_id: Uuid,
        profile_name: String,
        virtuals: Vec<VirtualPlayerProfile>,
        busy: ModalBusyLock,
        parent: Entity<PlayersWorkspace>,
    ) -> Self {
        let selected_vp_id = virtuals
            .iter()
            .find(|vp| vp.is_me)
            .or_else(|| virtuals.first())
            .map(|vp| vp.id);
        Self {
            profile_id,
            profile_name,
            virtuals,
            selected_vp_id,
            error: None,
            busy,
            parent,
            _task: None,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        let Some(vp) = self
            .selected_vp_id
            .and_then(|id| self.virtuals.iter().find(|v| v.id == id))
            .cloned()
        else {
            return;
        };
        let profile_id = self.profile_id;
        let locale = current_locale(cx);
        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade
                .add_virtual_member(vp.id, profile_id, vp.version)
                .await
        }) else {
            return;
        };
        self.busy.set_busy_cx(true, cx);
        self.error = None;
        cx.notify();

        let parent = self.parent.clone();
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = write_task.await;
            let _ = this.update_in(cx, |dlg, window, cx| {
                dlg.busy.set_busy_cx(false, cx);
                match res {
                    Ok(Ok(_updated)) => {
                        parent.update(cx, |ws, cx| {
                            ws.on_member_added_to_virtual(profile_id, cx);
                        });
                        window.close_dialog(cx);
                    }
                    Ok(Err(err)) => {
                        dlg.error = Some(format_domain_error(locale, &err).into());
                    }
                    Err(err) => {
                        dlg.error = Some(err.to_string().into());
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl Render for AddPlayerToVirtualDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let is_busy = self.busy.is_busy_cx(cx);
        let ent = cx.entity();

        let mut list = div().v_flex().gap(px(6.0));
        for vp in &self.virtuals {
            let vp_id = vp.id;
            let selected = self.selected_vp_id == Some(vp_id);
            let click_ent = ent.clone();
            list = list.child(
                gpui_kit::base::Button::new(SharedString::from(format!("add-to-vp-opt-{vp_id}")))
                    .aria_selected(selected)
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(if selected { p.accent } else { p.border })
                    .bg(if selected { p.selected } else { p.surface_alt })
                    .cursor_pointer()
                    .when(!is_busy, |btn| {
                        btn.on_click(move |_, _, cx| {
                            click_ent.update(cx, |dlg, cx| {
                                dlg.selected_vp_id = Some(vp_id);
                                cx.notify();
                            });
                        })
                    })
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_label()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(vp.name.clone()),
                            )
                            .when(vp.is_me, |row| {
                                row.child(
                                    div()
                                        .text_micro()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .bg(p.accent)
                                        .text_color(p.accent_text)
                                        .child(I18n::t(
                                            locale,
                                            "player-directory",
                                            "myProfileBadge",
                                        )),
                                )
                            }),
                    )
                    .child(div().text_meta().tabular_nums().text_color(p.muted).child(
                        I18n::format(
                            locale,
                            "virtual-player",
                            "memberCount",
                            &[("count", Param::from(vp.member_count))],
                        ),
                    )),
            );
        }

        div()
            .id("add-player-to-virtual-modal")
            .test_support()
            .v_flex()
            .gap(px(10.0))
            .child(
                dialog_card(p)
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(self.profile_name.clone()),
                    )
                    .child(div().text_meta().text_color(p.muted).child(I18n::t(
                        locale,
                        "virtual-player",
                        "addMemberHint",
                    )))
                    .child(list),
            )
            .when_some(self.error.clone(), |this, msg| {
                this.child(StatusBanner::new("add-to-vp-error", BannerKind::Error, msg).palette(p))
            })
    }
}

pub fn open_add_to_virtual_profile_dialog(
    profile_id: Uuid,
    profile_name: String,
    virtuals: Vec<VirtualPlayerProfile>,
    parent: Entity<PlayersWorkspace>,
    window: &mut Window,
    cx: &mut App,
) {
    if virtuals.is_empty() {
        return;
    }
    let locale = current_locale(cx);
    let busy = ModalBusyLock::new_entity(false, cx);
    let dlg = cx.new(|_| {
        AddPlayerToVirtualDialogView::new(profile_id, profile_name, virtuals, busy.clone(), parent)
    });
    let body_dlg = dlg.clone();
    let footer_dlg = dlg;

    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(I18n::t(locale, "player-directory", "addToVirtual"))
            .size(ModalSize::Compact)
            .busy_lock(busy),
        move |_: &mut Window, _: &mut App| body_dlg.clone().into_any_element(),
        Some(move |_: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            let loc = current_locale(cx);
            let is_busy = footer_dlg.read(cx).busy.is_busy_cx(cx);
            let can_submit = !is_busy && footer_dlg.read(cx).selected_vp_id.is_some();
            let submit_dlg = footer_dlg.clone();
            div()
                .h_flex()
                .gap(px(8.0))
                .child(
                    ActionButton::new("add-to-vp-cancel")
                        .icon(ActionIconName::Cancel)
                        .label(I18n::t(loc, "library", "cancel"))
                        .disabled(is_busy)
                        .palette(p)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    ActionButton::new("add-to-vp-confirm")
                        .icon(ActionIconName::Add)
                        .label(I18n::t(loc, "virtual-player", "add"))
                        .primary()
                        .disabled(!can_submit)
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            submit_dlg.update(cx, |d, cx| d.submit(window, cx));
                        }),
                )
                .into_any_element()
        }),
        None,
    );
}

// ---------------------------------------------------------------------------
// In-Place Bulk Match Analysis Dialog (keeps user inside Players workspace)
// ---------------------------------------------------------------------------

struct PlayerBulkAnalysisDialogView {
    match_ids: Vec<Uuid>,
    engines: Vec<EngineInfo>,
    selected_engine: MatchAnalysisEngine,
    selected_plies: i32,
    loading_engines: bool,
    accepted_count: usize,
    failures: Vec<(Uuid, String)>,
    error: Option<SharedString>,
    busy: ModalBusyLock,
    parent: Entity<PlayersWorkspace>,
    _load_task: Option<Task<()>>,
    _submit_task: Option<Task<()>>,
}

impl PlayerBulkAnalysisDialogView {
    fn new(
        match_ids: Vec<Uuid>,
        busy: ModalBusyLock,
        parent: Entity<PlayersWorkspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            match_ids,
            engines: Vec::new(),
            selected_engine: MatchAnalysisEngine::Gnubg,
            selected_plies: 3,
            loading_engines: true,
            accepted_count: 0,
            failures: Vec::new(),
            error: None,
            busy,
            parent,
            _load_task: None,
            _submit_task: None,
        };
        view.load_engine_defaults(cx);
        view
    }

    fn load_engine_defaults(&mut self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let Some(task) = spawn_facade_read(cx, |facade| async move {
            let engines = facade.list_engines().await?;
            let config = facade.get_configuration().await.ok();
            Ok::<_, DomainError>((engines, config))
        }) else {
            self.loading_engines = false;
            return;
        };
        self._load_task = Some(cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |view, cx| {
                view.loading_engines = false;
                match res {
                    Ok(Ok((engines, cfg))) => {
                        if let Some(cfg) = cfg {
                            let defaults = &cfg.active_profile.configuration.analysis;
                            view.selected_engine = analysis_engine(&defaults.engine);
                            view.selected_plies = defaults.plies;
                        }
                        view.engines = engines;
                        view.clamp_depth_for_engine();
                    }
                    Ok(Err(err)) => {
                        view.error = Some(format_domain_error(locale, &err).into());
                    }
                    Err(err) => {
                        view.error = Some(err.to_string().into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn clamp_depth_for_engine(&mut self) {
        let depths = EnginePurpose::Analysis.supported_depths(&self.engines, self.selected_engine);
        if let Some(depth) = supported_depth_or_first(&depths, self.selected_plies) {
            self.selected_plies = depth;
        }
    }

    fn submit_targets(&mut self, targets: Vec<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) || targets.is_empty() || self.loading_engines {
            return;
        }
        let locale = current_locale(cx);
        if !EnginePurpose::Analysis.engine_available(&self.engines, self.selected_engine) {
            self.error = Some(I18n::t(locale, "library", "analysisEngineUnavailable").into());
            cx.notify();
            return;
        }
        if !EnginePurpose::Analysis
            .supported_depths(&self.engines, self.selected_engine)
            .contains(&self.selected_plies)
        {
            return;
        }
        let engine = self.selected_engine;
        let plies = self.selected_plies;
        let Some(task) = spawn_facade_write(cx, move |facade| async move {
            let mut accepted = 0usize;
            let mut failed = Vec::new();
            for match_id in targets {
                let req = MatchAnalysisRequest {
                    game_no: None,
                    engine_id: Some(engine),
                    plies: Some(plies),
                };
                match facade.create_match_analysis(match_id, req).await {
                    Ok(_) => accepted += 1,
                    Err(err) => failed.push((match_id, format_domain_error(locale, &err))),
                }
            }
            (accepted, failed)
        }) else {
            return;
        };

        self.busy.set_busy_cx(true, cx);
        self.error = None;
        self.failures.clear();
        cx.notify();

        let parent = self.parent.clone();
        self._submit_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.busy.set_busy_cx(false, cx);
                match res {
                    Ok((accepted, failed)) => {
                        view.accepted_count += accepted;
                        view.failures = failed;
                        if accepted > 0 {
                            let total_accepted = view.accepted_count;
                            parent.update(cx, |ws, cx| {
                                ws.on_bulk_analysis_submitted(total_accepted, cx);
                            });
                        }
                        if view.failures.is_empty() {
                            window.close_dialog(cx);
                        }
                    }
                    Err(err) => {
                        view.error = Some(err.to_string().into());
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl Render for PlayerBulkAnalysisDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let busy = self.busy.is_busy_cx(cx);
        let ent = cx.entity();
        let depths = EnginePurpose::Analysis.supported_depths(&self.engines, self.selected_engine);
        let can_submit = !busy
            && !self.loading_engines
            && EnginePurpose::Analysis.engine_available(&self.engines, self.selected_engine)
            && depths.contains(&self.selected_plies);

        let engine_group = engine_radios(
            "players-bulk-engine-group",
            EnginePurpose::Analysis,
            &self.engines,
            self.selected_engine,
            locale,
            cx.listener(|view, &engine, _, cx| {
                view.selected_engine = engine;
                view.clamp_depth_for_engine();
                cx.notify();
            }),
        )
        .disabled(busy || self.loading_engines);

        let depth_group = depth_radios(
            "players-bulk-depth-group",
            locale,
            depths,
            self.selected_plies,
            cx.listener(|view, &depth, _, cx| {
                view.selected_plies = depth;
                cx.notify();
            }),
        )
        .disabled(busy || self.loading_engines);

        let matches_heading = I18n::format(
            locale,
            "library",
            "matchesToAnalyze",
            &[("count", Param::from(self.match_ids.len() as i64))],
        );

        div()
            .id("players-bulk-analysis-modal")
            .test_support()
            .v_flex()
            .gap(px(12.0))
            .when_some(self.error.clone(), |el, err| {
                el.child(StatusBanner::new("players-bulk-error", BannerKind::Error, err).palette(p))
            })
            .child(
                dialog_card(p)
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(matches_heading),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_label()
                                    .text_color(p.muted)
                                    .child(I18n::t(locale, "profile", "engine")),
                            )
                            .child(engine_group),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap(px(4.0))
                            .child(div().text_label().text_color(p.muted).child(I18n::t(
                                locale,
                                "app",
                                "matchAnalysis.depth",
                            )))
                            .child(depth_group),
                    ),
            )
            .when(self.accepted_count > 0, |el| {
                el.child(
                    StatusBanner::new(
                        "players-bulk-accepted",
                        BannerKind::Success,
                        I18n::format(
                            locale,
                            "library",
                            "analysisAccepted",
                            &[("count", Param::from(self.accepted_count as i64))],
                        ),
                    )
                    .palette(p),
                )
            })
            .when(!self.failures.is_empty(), |el| {
                let mut fail_box = div()
                    .v_flex()
                    .gap(px(3.0))
                    .p(px(8.0))
                    .rounded(px(6.0))
                    .bg(p.danger_bg)
                    .border_1()
                    .border_color(p.danger_border);
                for (_, err) in self.failures.iter().take(6) {
                    fail_box = fail_box.child(
                        div()
                            .text_meta()
                            .text_color(p.danger_text)
                            .truncate()
                            .child(err.clone()),
                    );
                }
                el.child(fail_box)
            })
            .child(
                dialog_footer_row(p)
                    .child(
                        ActionButton::new("players-bulk-cancel")
                            .label(I18n::t(locale, "library", "close"))
                            .disabled(busy)
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .when(!self.failures.is_empty(), |el| {
                        let ent_retry = ent.clone();
                        let failed_ids: Vec<Uuid> =
                            self.failures.iter().map(|(id, _)| *id).collect();
                        el.child(
                            ActionButton::new("players-bulk-retry")
                                .icon(ActionIconName::Refresh)
                                .label(I18n::t(locale, "library", "retryAnalysis"))
                                .primary()
                                .disabled(!can_submit)
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    let ids = failed_ids.clone();
                                    ent_retry.update(cx, |v, cx| v.submit_targets(ids, window, cx));
                                }),
                        )
                    })
                    .when(self.failures.is_empty(), |el| {
                        let ent_start = ent.clone();
                        let all_ids = self.match_ids.clone();
                        el.child(
                            ActionButton::new("players-bulk-start")
                                .icon(ActionIconName::Analysis)
                                .label(if busy {
                                    I18n::t(locale, "app", "matchAnalysis.submitting")
                                } else {
                                    I18n::t(locale, "library", "analyzeSelection")
                                })
                                .primary()
                                .disabled(!can_submit || all_ids.is_empty())
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    let ids = all_ids.clone();
                                    ent_start.update(cx, |v, cx| v.submit_targets(ids, window, cx));
                                }),
                        )
                    }),
            )
    }
}

pub fn open_bulk_analysis_dialog(
    match_ids: Vec<Uuid>,
    parent: Entity<PlayersWorkspace>,
    window: &mut Window,
    cx: &mut App,
) {
    if match_ids.is_empty() {
        return;
    }
    let locale = current_locale(cx);
    let busy = ModalBusyLock::new_entity(false, cx);
    let view = cx.new(|cx| PlayerBulkAnalysisDialogView::new(match_ids, busy.clone(), parent, cx));

    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(I18n::t(locale, "library", "analyzeSelection"))
            .size(ModalSize::Standard)
            .busy_lock(busy),
        move |_, _| view.clone().into_any_element(),
        None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        None,
    );
}

// ---------------------------------------------------------------------------
// Add Decision(s) to Study Deck Dialog (from Insights Inspector)
// ---------------------------------------------------------------------------

type DeckDoneCallback = Rc<dyn Fn(SharedString, &mut App) + 'static>;

struct InsightDecisionDeckDialogView {
    references: Vec<MistakeReference>,
    busy: ModalBusyLock,
    on_done: DeckDoneCallback,
    decks: Vec<Deck>,
    selected_deck_id: Option<Uuid>,
    new_deck_input: Entity<InputState>,
    submitting: bool,
    creating: bool,
    error: Option<SharedString>,
    _load_task: Option<Task<()>>,
    _action_task: Option<Task<()>>,
}

impl InsightDecisionDeckDialogView {
    fn new(
        references: Vec<MistakeReference>,
        busy: ModalBusyLock,
        on_done: DeckDoneCallback,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = current_locale(cx);
        let new_deck_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(I18n::t(locale, "position-browser", "deckName"))
        });
        let mut view = Self {
            references,
            busy,
            on_done,
            decks: Vec::new(),
            selected_deck_id: None,
            new_deck_input,
            submitting: false,
            creating: false,
            error: None,
            _load_task: None,
            _action_task: None,
        };
        view.load_decks(cx);
        view
    }

    fn load_decks(&mut self, cx: &mut Context<Self>) {
        let Some(task) = spawn_facade_read(cx, |facade| async move { facade.list_decks().await })
        else {
            return;
        };
        self._load_task = Some(cx.spawn(async move |this, cx| {
            let Ok(Ok(decks)) = task.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if view.selected_deck_id.is_none() {
                    view.selected_deck_id = decks.first().map(|d| d.id);
                }
                view.decks = decks;
                cx.notify();
            });
        }));
    }

    fn create_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_deck_input.read(cx).value().trim().to_string();
        if name.is_empty() || self.creating || self.submitting {
            return;
        }
        let Some(task) =
            spawn_facade_write(
                cx,
                move |facade| async move { facade.create_deck(name).await },
            )
        else {
            return;
        };
        self.creating = true;
        self.busy.set_busy_cx(true, cx);
        self.error = None;
        cx.notify();

        self._action_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.creating = false;
                view.busy.set_busy_cx(false, cx);
                match format_facade_task_result(current_locale(cx), res) {
                    Ok(deck) => {
                        view.selected_deck_id = Some(deck.id);
                        view.decks.push(deck);
                        view.new_deck_input
                            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                    }
                    Err(err) => {
                        view.error = Some(err.into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(deck_id) = self.selected_deck_id else {
            return;
        };
        if self.submitting || self.creating {
            return;
        }
        let refs = self.references.clone();
        let Some(task) = spawn_facade_write(cx, move |facade| async move {
            facade.add_decisions_to_deck(deck_id, refs).await
        }) else {
            window.close_dialog(cx);
            return;
        };
        self.submitting = true;
        self.busy.set_busy_cx(true, cx);
        self.error = None;
        cx.notify();

        self._action_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.submitting = false;
                view.busy.set_busy_cx(false, cx);
                let locale = current_locale(cx);
                match format_facade_task_result(locale, res) {
                    Ok(outcome) => {
                        let summary = format_decision_deck_outcome(locale, &outcome);
                        let cb = Rc::clone(&view.on_done);
                        cb(summary.into(), cx);
                        window.close_dialog(cx);
                    }
                    Err(err) => {
                        view.error = Some(err.into());
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl Render for InsightDecisionDeckDialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);
        let ds = |k: &'static str| I18n::t(locale, "decision-search", k);
        let disabled = self.submitting || self.creating;
        let ent = cx.entity();

        let decks_row = deck_picker(
            "insight-deck-picker",
            &self.decks,
            self.selected_deck_id,
            disabled,
            |view, id, _, _| view.selected_deck_id = Some(id),
            window,
            cx,
        );

        let add_lbl = if self.submitting {
            ds("addingDecisions").to_string()
        } else {
            I18n::format(
                locale,
                "decision-search",
                "addDecisions",
                &[("count", Param::from(self.references.len() as i64))],
            )
        };

        div()
            .id("insight-decision-deck-modal")
            .test_support()
            .v_flex()
            .gap(px(12.0))
            .child(dialog_card(p).child(decks_row))
            .child(
                dialog_section_card(pb("createDeck"), None, p).child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div().flex_1().min_w_0().child(
                                Input::new(&self.new_deck_input)
                                    .id("insight-new-deck-in")
                                    .disabled(disabled),
                            ),
                        )
                        .child({
                            let ent_c = ent.clone();
                            ActionButton::new("insight-create-deck-btn")
                                .icon(ActionIconName::Add)
                                .label(pb("createDeck"))
                                .disabled(
                                    disabled
                                        || self.new_deck_input.read(cx).value().trim().is_empty(),
                                )
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    ent_c.update(cx, |v, cx| v.create_deck(window, cx));
                                })
                        }),
                ),
            )
            .when_some(self.error.clone(), |this, err| {
                this.child(StatusBanner::new("insight-deck-err", BannerKind::Error, err).palette(p))
            })
            .child(
                dialog_footer_row(p)
                    .child(
                        ActionButton::new("insight-deck-cancel")
                            .label(I18n::t(locale, "library", "cancel"))
                            .disabled(disabled)
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child({
                        let ent_s = ent.clone();
                        ActionButton::new("insight-deck-submit")
                            .icon(ActionIconName::Add)
                            .label(add_lbl)
                            .primary()
                            .disabled(disabled || self.selected_deck_id.is_none())
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_s.update(cx, |v, cx| v.submit(window, cx));
                            })
                    }),
            )
    }
}

pub(super) fn open_add_decision_to_deck_dialog(
    references: Vec<MistakeReference>,
    on_done: DeckDoneCallback,
    window: &mut Window,
    cx: &mut App,
) {
    if references.is_empty() {
        return;
    }
    let locale = current_locale(cx);
    let busy = ModalBusyLock::new_entity(false, cx);
    let view = cx.new(|cx| {
        InsightDecisionDeckDialogView::new(references, busy.clone(), on_done, window, cx)
    });

    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(I18n::t(locale, "player-insights", "addToDeck"))
            .size(ModalSize::Standard)
            .busy_lock(busy),
        move |_, _| view.clone().into_any_element(),
        None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revision_conflict_recognizes_409_and_404_only() {
        assert!(is_revision_conflict(&DomainError::conflict("stale")));
        assert!(is_revision_conflict(&DomainError::missing()));
        assert!(!is_revision_conflict(&DomainError::invalid("bad input")));
    }

    #[gpui_kit::test]
    fn add_member_tells_players_with_the_same_name_apart(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt;
        use neondojo::player_directory::PlayerProfile;

        let hit = |platform: &str| PlayerSearchHit {
            profile: PlayerProfile {
                id: Uuid::new_v4(),
                display_name: "Alex".into(),
                first_name: "Alex".into(),
                last_name: String::new(),
                match_count: 1,
                game_count: 1,
                version: 1,
                country_code: None,
                virtual_profile: None,
            },
            matching_alias: None,
            name_platforms: vec![platform.into()],
        };
        let hits = vec![hit(""), hit("neondojo")];
        let ids: Vec<_> = hits.iter().map(|hit| hit.profile.id).collect();
        let group = VirtualPlayerDetails {
            profile: VirtualPlayerProfile {
                id: Uuid::new_v4(),
                name: "Alex Rivera".into(),
                is_me: false,
                version: 1,
                member_count: 0,
                match_count: 0,
                rateable_match_count: 0,
                game_count: 0,
            },
            members: Vec::new(),
            ratings: Vec::new(),
            rating_history: Vec::new(),
        };
        let (window, _) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            gpui_kit::open_window(Default::default(), cx, |window, cx| {
                let parent = cx.new(|cx| PlayersWorkspace::new(window, cx));
                let busy = ModalBusyLock::new_entity(false, cx);
                cx.new(|cx| {
                    let mut dialog =
                        VirtualProfileMemberDialogView::new(group, busy, parent, window, cx);
                    dialog.candidates = hits;
                    dialog
                })
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let context = |id: Uuid| {
                window
                    .find(SharedString::from(format!("vp-cand-context-{id}")))
                    .label()
                    .map(str::to_owned)
            };
            let local = I18n::t(Locale::En, "player-directory", "local");
            assert_eq!(context(ids[0]).as_deref(), Some(local));
            assert_eq!(context(ids[1]).as_deref(), Some("NeonDojo"));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn interrupted_tasks_unlock_the_dialogs_and_show_an_error(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use neondojo::player_directory::PlayerProfile;

        let (window, parent) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            let opened = gpui_kit::open_window(Default::default(), cx, |window, cx| {
                cx.new(|cx| PlayersWorkspace::new(window, cx))
            })
            .unwrap();
            crate::app_context::connect_interrupted_test_backend(cx);
            opened
        });
        let message = I18n::t(Locale::En, "app", "error.taskInterrupted");
        let player = PlayerDetails {
            profile: PlayerProfile {
                id: Uuid::new_v4(),
                display_name: "Alpha".into(),
                first_name: "Alpha".into(),
                last_name: String::new(),
                match_count: 1,
                game_count: 1,
                version: 1,
                country_code: None,
                virtual_profile: None,
            },
            birth_year: None,
            profile_pr: None,
            comment: String::new(),
            tags: Vec::new(),
            aliases: Vec::new(),
            ratings: Vec::new(),
            rating_history: Vec::new(),
            rateable_match_count: 1,
        };
        let group = VirtualPlayerDetails {
            profile: VirtualPlayerProfile {
                id: Uuid::new_v4(),
                name: "Me".into(),
                is_me: true,
                version: 1,
                member_count: 0,
                match_count: 0,
                rateable_match_count: 0,
                game_count: 0,
            },
            members: Vec::new(),
            ratings: Vec::new(),
            rating_history: Vec::new(),
        };
        let [merge_busy, rename_busy, member_busy, delete_busy, deck_busy] =
            cx.update(|cx| [(); 5].map(|_| ModalBusyLock::new_entity(false, cx)));

        let (merge, rename, member, delete, deck) = cx
            .update_window(window, |_, window, cx| {
                let mode = VirtualNameMode::Rename {
                    id: group.profile.id,
                    version: 1,
                    original: "Me".into(),
                };
                (
                    cx.new(|cx| {
                        PlayerMergeDialogView::new(
                            player,
                            merge_busy.clone(),
                            parent.clone(),
                            window,
                            cx,
                        )
                    }),
                    cx.new(|cx| {
                        VirtualProfileNameDialogView::new(
                            mode,
                            rename_busy.clone(),
                            parent.clone(),
                            window,
                            cx,
                        )
                    }),
                    cx.new(|cx| {
                        VirtualProfileMemberDialogView::new(
                            group.clone(),
                            member_busy.clone(),
                            parent.clone(),
                            window,
                            cx,
                        )
                    }),
                    cx.new(|_| {
                        VirtualProfileDeleteDialogView::new(
                            &group,
                            delete_busy.clone(),
                            parent.clone(),
                        )
                    }),
                    cx.new(|cx| {
                        InsightDecisionDeckDialogView::new(
                            Vec::new(),
                            deck_busy.clone(),
                            Rc::new(|_, _| panic!("an interrupted transfer must not finish")),
                            window,
                            cx,
                        )
                    }),
                )
            })
            .unwrap();

        // Both searches start when their dialog opens.
        cx.read(|cx| assert!(merge.read(cx).loading && member.read(cx).loading));
        cx.run_until_parked();
        cx.read(|cx| {
            assert!(!merge.read(cx).loading && !member.read(cx).loading);
            assert_eq!(merge.read(cx).error.as_deref(), Some(message));
            assert_eq!(member.read(cx).error.as_deref(), Some(message));
        });

        cx.update_window(window, |_, window, cx| {
            merge.update(cx, |dlg, cx| {
                dlg.error = None;
                dlg.reload_after_conflict(cx);
            });
            rename.update(cx, |dlg, cx| dlg.reload_rename(window, cx));
            member.update(cx, |dlg, cx| {
                dlg.error = None;
                dlg.reload_after_conflict(cx);
            });
            delete.update(cx, |dlg, cx| dlg.reload_after_conflict(cx));
            deck.update(cx, |dlg, cx| {
                dlg.new_deck_input
                    .update(cx, |input, cx| input.set_value("Openings", window, cx));
                dlg.create_deck(window, cx);
                assert!(dlg.creating);
            });
            for busy in [
                &merge_busy,
                &rename_busy,
                &member_busy,
                &delete_busy,
                &deck_busy,
            ] {
                assert!(busy.is_busy_cx(cx));
            }
        })
        .unwrap();
        cx.run_until_parked();
        cx.read(|cx| {
            for busy in [
                &merge_busy,
                &rename_busy,
                &member_busy,
                &delete_busy,
                &deck_busy,
            ] {
                assert!(!busy.is_busy_cx(cx));
            }
            for error in [
                &merge.read(cx).error,
                &rename.read(cx).error,
                &member.read(cx).error,
                &delete.read(cx).error,
                &deck.read(cx).error,
            ] {
                assert_eq!(error.as_deref(), Some(message));
            }
            assert!(!deck.read(cx).creating);
        });

        cx.update_window(window, |_, window, cx| {
            deck.update(cx, |dlg, cx| {
                dlg.selected_deck_id = Some(Uuid::new_v4());
                dlg.submit(window, cx);
                assert!(dlg.submitting && dlg.error.is_none());
            });
        })
        .unwrap();
        cx.run_until_parked();
        cx.read(|cx| {
            assert!(!deck.read(cx).submitting && !deck_busy.is_busy_cx(cx));
            assert_eq!(deck.read(cx).error.as_deref(), Some(message));
        });
    }
}
