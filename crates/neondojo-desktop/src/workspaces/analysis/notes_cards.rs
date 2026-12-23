//! Notes and Cards Inspector sub-views + `MoveNotesDialog`:
//! - **Notes tab**: `NotesPanel` (`Match` / `Game` / `Position` scopes),
//!   read-only `ImportNotes` warnings, persistent drafts surviving game &
//!   position navigation (`NotesDraftCache`), `expected_version`
//!   conflict banner preserving user drafts, ≤30 tags / ≤64 chars, and
//!   `MoveNotesDialog` browsing all game decisions (incl. cube-only actions)
//!   with mini `BoardView` + imported analysis + per-move notes.
//! - **Cards tab**: `AddCardsPanel` + `CardSuggestionsPanel` with deck picker,
//!   inline deck creation, and mini `BoardView` previews per suggestion.

use super::candidate_data::candidate_notation;
use super::state::{
    ActionCb, ClickCb, MAX_ANNOTATION_TAGS, MAX_COMMENT_CHARS, NoteDraft, NoteTargetKey,
    NotesDraftCache,
};
use crate::app_context::{DesktopAppContext, themed_board};
use crate::i18n::{LocaleGlobal, UiText, current_locale, localized_input};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::TokioBridge;
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalConfig, ModalSize, open_modal_dialog};
use crate::ui::tags::{edit_tag_cloud, tag_badge, tag_color, tag_dot};
use crate::ui::text_nav::{TextNavBar, TextNavDensity, TextNavItem};
use crate::workspaces::study::common::{game_plan_label, mistake_kind_label};
use gpui_kit::{
    AnyElement, App, AppContext, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt,
    Window,
    base::StyledExt,
    component::input::{Input, InputEvent, InputState, Textarea, TextareaState},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::{
    annotations::{AnnotationKind, AnnotationTagStyle},
    imported_analysis::ImportedAnalysisRecord,
    learning::{CardSuggestion, CardSuggestions, Deck, SuggestionReference},
    model::{ImportWarning, Position},
    move_catalog::StoredMove,
    review_decisions::ReviewDecision,
};
use neondojo_board::{BoardPosition, BoardView};
use neondojo_i18n::{I18n, Locale, format_decimal, localize_decision};
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

pub(crate) fn note_comment_input(window: &mut Window, cx: &mut App) -> Entity<TextareaState> {
    cx.new(|cx| {
        cx.observe_global_in::<LocaleGlobal>(window, |input: &mut TextareaState, window, cx| {
            input.set_placeholder(
                I18n::t(current_locale(cx), "annotation", "commentPlaceholder"),
                window,
                cx,
            );
        })
        .detach();
        TextareaState::new(window, cx).rows(4).placeholder(I18n::t(
            current_locale(cx),
            "annotation",
            "commentPlaceholder",
        ))
    })
}

// ── Notes Panel ──────────────────────────────────────────────────────────────

#[derive(Clone)]
pub struct NotesCallbacks {
    pub on_select_scope: ActionCb<AnnotationKind>,
    pub on_add_tag: ClickCb,
    pub on_remove_tag: ActionCb<String>,
    pub on_save_note: ClickCb,
    pub on_load_latest_conflict: ClickCb,
    pub on_rebase_and_save_conflict: ClickCb,
    pub on_open_move_notes_dialog: ClickCb,
}

pub struct NotesViewProps<'a> {
    pub scope: AnnotationKind,
    pub target_key: Option<NoteTargetKey>,
    pub draft: Option<&'a NoteDraft>,
    pub saving: bool,
    pub saved_feedback: bool,
    pub validation_error: Option<&'a UiText>,
    pub tag_input: &'a Entity<InputState>,
    pub tag_cloud: AnyElement,
    pub tag_styles: &'a [AnnotationTagStyle],
    pub comment_input: &'a Entity<TextareaState>,
    pub import_warnings: &'a [ImportWarning],
    pub has_game_target: bool,
    pub has_position_target: bool,
    /// The decision a position note belongs to.
    pub target_caption: Option<String>,
    pub source_available: bool,
    pub callbacks: NotesCallbacks,
    pub palette: NeonPalette,
}

fn game_caption(game_no: i32, locale: Locale) -> String {
    I18n::format(
        locale,
        "annotation",
        "game",
        &[("number", i64::from(game_no).into())],
    )
}

/// Names a cube action, which has no ply of its own.
pub(super) fn cube_caption(game_no: i32, notation: &str, cx: &App) -> String {
    let locale = current_locale(cx);
    let action = localize_decision(locale, notation);
    format!("{} · {action}", game_caption(game_no, locale))
}

pub(super) fn position_caption(position: &Position, cx: &App) -> String {
    let locale = current_locale(cx);
    let game = game_caption(position.game_no, locale);
    let ply = I18n::format(
        locale,
        "annotation",
        "ply",
        &[("number", i64::from(position.ply).into())],
    );
    let notation = candidate_notation(locale, position, &position.notation);
    format!("{game} · {ply} · {notation}")
}

/// Renders the Notes inspector tab (`Match` / `Game` / `Position` scopes + ImportNotes).
pub fn render_notes_inspector(props: NotesViewProps<'_>, cx: &App) -> impl IntoElement {
    let locale = current_locale(cx);
    let p = props.palette;

    let mut scope_items = vec![
        TextNavItem::new("match", I18n::t(locale, "annotation", "match"))
            .element_id("notes-scope-match")
            .disabled(!props.source_available),
        TextNavItem::new("game", I18n::t(locale, "library", "game"))
            .element_id("notes-scope-game")
            .disabled(!props.has_game_target),
        TextNavItem::new("position", I18n::t(locale, "annotation", "position"))
            .element_id("notes-scope-position")
            .disabled(!props.has_position_target),
    ];
    if !props.source_available {
        scope_items.retain(|i| i.id.as_ref() == "position");
    }

    let active_scope_id = match props.scope {
        AnnotationKind::Match => "match",
        AnnotationKind::Game => "game",
        AnnotationKind::Position | AnnotationKind::Move => "position",
    };

    let on_scope = props.callbacks.on_select_scope.clone();
    let scope_nav = TextNavBar::new("notes-scope-nav", scope_items)
        .active(Some(active_scope_id))
        .density(TextNavDensity::Compact)
        .palette(p)
        .on_select(move |id, w, cx| {
            let kind = match id {
                "match" => AnnotationKind::Match,
                "game" => AnnotationKind::Game,
                _ => AnnotationKind::Position,
            };
            on_scope(kind, w, cx);
        });

    let on_move_notes = props.callbacks.on_open_move_notes_dialog.clone();
    let on_add_tag = props.callbacks.on_add_tag.clone();
    let on_save = props.callbacks.on_save_note.clone();
    let on_load_latest = props.callbacks.on_load_latest_conflict.clone();
    let on_rebase = props.callbacks.on_rebase_and_save_conflict.clone();

    let tags = props.draft.map(|d| d.tags.clone()).unwrap_or_default();
    let dirty = props.draft.is_some_and(|d| d.dirty);
    let version = props.draft.map(|d| d.base_version).unwrap_or(0);
    let has_conflict = props.draft.is_some_and(|d| d.has_conflict);
    let comment_len = props.comment_input.read(cx).value().chars().count();

    let mut root = div()
        .id("analysis-notes-inspector")
        .test_support()
        .v_flex()
        .gap(px(10.0))
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .pb(px(4.0))
                .border_b_1()
                .border_color(p.border)
                .child(scope_nav)
                .when(props.has_game_target, |el| {
                    el.child(
                        ActionButton::new("open-move-notes-dialog-btn")
                            .label(I18n::t(locale, "annotation", "moveNotes"))
                            .icon(ActionIconName::Notes)
                            .palette(p)
                            .on_click(move |ev, w, cx| on_move_notes(ev, w, cx)),
                    )
                }),
        )
        // On its own line: long notation would push the button out of the inspector.
        .when_some(props.target_caption, |el, caption| {
            el.child(
                div()
                    .id("notes-target-caption")
                    .test_support()
                    .text_meta()
                    .child(caption),
            )
        });

    // 409 optimistic-concurrency conflict banner preserving the user's draft
    if has_conflict {
        let warning = I18n::t(locale, "annotation", "draftConflict");
        let load_cb = on_load_latest.clone();
        let rebase_cb = on_rebase.clone();
        root = root.child(
            div()
                .id("notes-conflict-banner")
                .test_support()
                .role(gpui_kit::accesskit::Role::Alert)
                .aria_label(warning)
                .v_flex()
                .gap(px(6.0))
                .p(px(10.0))
                .rounded(px(6.0))
                .bg(p.warning_bg)
                .border_1()
                .border_color(p.danger_border)
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.warning_text)
                        .child(warning),
                )
                .child(
                    div()
                        .h_flex()
                        .gap(px(8.0))
                        .child(
                            ActionButton::new("notes-conflict-load-latest")
                                .label(I18n::t(locale, "annotation", "loadLatest"))
                                .palette(p)
                                .on_click(move |ev, w, cx| load_cb(ev, w, cx)),
                        )
                        .child(
                            ActionButton::new("notes-conflict-overwrite")
                                .label(I18n::t(locale, "annotation", "overwriteDraft"))
                                .primary()
                                .palette(p)
                                .on_click(move |ev, w, cx| rebase_cb(ev, w, cx)),
                        ),
                ),
        );
    }

    let validation = if comment_len > MAX_COMMENT_CHARS {
        Some(I18n::t(locale, "annotation", "commentTooLong").into())
    } else {
        props.validation_error.map(|message| message.resolve(cx))
    };
    if let Some(val_err) = validation {
        root = root.child(
            StatusBanner::new("notes-validation-error", BannerKind::Error, val_err).palette(p),
        );
    }

    // Tag editor (<= 30 tags)
    let tag_section = div()
        .v_flex()
        .gap(px(6.0))
        .p(px(10.0))
        .rounded(px(6.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(I18n::t(locale, "annotation", "tags")),
                )
                .child(
                    div()
                        .text_micro()
                        .tabular_nums()
                        .text_color(p.muted)
                        .child(format!("{}/{MAX_ANNOTATION_TAGS}", tags.len())),
                ),
        )
        .child(
            div()
                .h_flex()
                .flex_wrap()
                .gap(px(4.0))
                .children(tags.iter().enumerate().map(|(i, tag)| {
                    let t_rem = tag.clone();
                    let on_rem = props.callbacks.on_remove_tag.clone();
                    div()
                        .id(SharedString::from(format!("note-tag-chip-{i}")))
                        .test_support()
                        .h_flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(px(99.0))
                        .bg(p.selected)
                        .border_1()
                        .border_color(p.border)
                        .text_micro()
                        .text_color(p.text)
                        .children(tag_color(props.tag_styles, tag).map(tag_dot))
                        .child(tag.clone())
                        .child(
                            gpui_kit::base::Button::new(SharedString::from(format!(
                                "note-tag-del-{i}"
                            )))
                            .accessibility_label(I18n::format(
                                locale,
                                "annotation",
                                "removeTag",
                                &[("tag", tag.clone().into())],
                            ))
                            .cursor_pointer()
                            .text_color(p.muted)
                            .on_click(move |_, w, cx| on_rem(t_rem.clone(), w, cx))
                            .child("×"),
                        )
                })),
        )
        .child(
            div()
                .h_flex()
                .items_center()
                .gap(px(6.0))
                .child(div().flex_1().child(Input::new(props.tag_input)))
                .child(
                    ActionButton::new("note-add-tag-btn")
                        .label(I18n::t(locale, "annotation", "addTag"))
                        .icon(ActionIconName::Tags)
                        .disabled(tags.len() >= MAX_ANNOTATION_TAGS || props.target_key.is_none())
                        .palette(p)
                        .on_click(move |ev, w, cx| on_add_tag(ev, w, cx)),
                ),
        );

    let tag_section = tag_section.child(props.tag_cloud);

    // Comment editor (<= 20,000 chars) + Save button
    let comment_section = div()
        .v_flex()
        .gap(px(6.0))
        .p(px(10.0))
        .rounded(px(6.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(I18n::t(locale, "annotation", "comment")),
                )
                .child(
                    div()
                        .text_micro()
                        .tabular_nums()
                        .text_color(p.muted)
                        .child(format!("v{version} · {comment_len}/{MAX_COMMENT_CHARS}")),
                ),
        )
        .child(div().id("note-comment").test_support().child(
            Textarea::new(props.comment_input).aria_label(I18n::t(locale, "annotation", "comment")),
        ))
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_micro()
                        .text_color(if props.saved_feedback {
                            p.success_text
                        } else {
                            p.muted
                        })
                        .child(if props.saved_feedback {
                            I18n::t(locale, "annotation", "saved")
                        } else if dirty {
                            I18n::t(locale, "annotation", "unsaved")
                        } else {
                            ""
                        }),
                )
                .child(
                    ActionButton::new("note-save-btn")
                        .label(I18n::t(
                            locale,
                            "annotation",
                            if props.saving { "saving" } else { "save" },
                        ))
                        .icon(ActionIconName::Save)
                        .shortcut("Cmd+S")
                        .primary()
                        .disabled(
                            props.saving
                                || props.target_key.is_none()
                                || comment_len > MAX_COMMENT_CHARS,
                        )
                        .palette(p)
                        .on_click(move |ev, w, cx| on_save(ev, w, cx)),
                ),
        );

    root = root.child(tag_section).child(comment_section);

    // Read-only ImportNotes section
    if !props.import_warnings.is_empty() {
        root = root.child(
            div()
                .id("analysis-import-notes-section")
                .test_support()
                .v_flex()
                .gap(px(4.0))
                .p(px(10.0))
                .rounded(px(6.0))
                .bg(p.surface)
                .border_1()
                .border_color(p.border)
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.warning_text)
                        .child(I18n::format(
                            locale,
                            "library",
                            "importNotesCount",
                            &[("count", props.import_warnings.len().into())],
                        )),
                )
                .children(props.import_warnings.iter().map(|w| {
                    let desc = crate::workspaces::library::state::format_import_warning(w, locale);
                    div().text_meta().text_color(p.muted).child(desc)
                })),
        );
    }

    root
}

// ── MoveNotesDialog Modal ────────────────────────────────────────────────────

/// The last target and value put in a particular editor. GPUI may deliver a
/// cache notification before the Change event for text already in the field.
#[derive(Default)]
pub(super) struct NoteEditorBinding {
    target: Option<NoteTargetKey>,
    text: String,
}

impl NoteEditorBinding {
    pub(super) fn record_input(
        &mut self,
        input: &Entity<TextareaState>,
        drafts: &Entity<NotesDraftCache>,
        cx: &mut App,
    ) -> Result<(), UiText> {
        let value = input.read(cx).value();
        if value.as_ref() != self.text {
            self.text = value.to_string();
            if let Some(target) = self.target {
                return drafts
                    .as_mut(cx)
                    .ensure_entry(target)
                    .set_comment(self.text.clone());
            }
        }
        Ok(())
    }

    /// Follows `target` and its draft. Returns whether the target or its comment changed.
    pub(super) fn sync(
        &mut self,
        drafts: &Entity<NotesDraftCache>,
        target: Option<NoteTargetKey>,
        input: &Entity<TextareaState>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        // Preserve pending input for its original target before following the cache.
        // Over-limit drafts also belong in the cache; Save validates them again.
        let _ = self.record_input(input, drafts, cx);
        let target_changed = std::mem::replace(&mut self.target, target) != target;
        let comment = target
            .and_then(|key| drafts.read(cx).get(key))
            .map_or("", |d| d.comment.as_str());
        if self.text == comment {
            return target_changed;
        }
        self.text = comment.to_owned();
        input.update(cx, |field, cx| {
            field.set_value(self.text.clone(), window, cx)
        });
        true
    }
}

struct MoveNotesDialogState {
    moves: Vec<StoredMove>,
    selected_idx: usize,
    imported: Vec<ImportedAnalysisRecord>,
    drafts: Entity<NotesDraftCache>,
    saving: bool,
    status_msg: Option<UiText>,
    board_view: Entity<BoardView>,
    comment_input: Entity<TextareaState>,
    comment_binding: NoteEditorBinding,
    _comment_subscription: Subscription,
    tag_input: Entity<InputState>,
    tag_styles: Vec<AnnotationTagStyle>,
}

/// Creates the thumbnail of a suggested position in the applied board artwork.
pub(super) fn suggestion_board(
    ix: usize,
    position: BoardPosition,
    players: &[SharedString; 2],
    cx: &mut App,
) -> Entity<BoardView> {
    cx.new(|cx| {
        let id = SharedString::from(format!("suggestion-mini-board-{ix}"));
        let mut view = themed_board(id, cx);
        view.set_players(players[0].as_ref(), players[1].as_ref(), cx);
        view.set_show_player_bars(false, cx);
        view.set_show_pip_counts(false, cx);
        view.allow_thumbnail_size(cx);
        view.set_position(position, cx);
        view
    })
}

/// Opens the `MoveNotesDialog` modal browsing all game decisions (checker + cube)
/// with a mini `BoardView`, imported analysis records, and per-move notes editor.
pub fn open_move_notes_dialog(
    drafts: Entity<NotesDraftCache>,
    game_no: i32,
    moves: Vec<StoredMove>,
    selected: Option<NoteTargetKey>,
    players: [String; 2],
    window: &mut Window,
    cx: &mut App,
) {
    let initial_idx = selected
        .and_then(|key| moves.iter().position(|mv| move_note_key(mv) == key))
        .unwrap_or(0);

    let board_view = cx.new(|cx| {
        let mut bv = themed_board("move-notes-mini-board", cx);
        bv.set_players(players[0].clone(), players[1].clone(), cx);
        bv.set_show_player_bars(false, cx);
        bv
    });
    let comment_input = note_comment_input(window, cx);
    let tag_input = localized_input("annotation", "tagPlaceholder", window, cx);

    let state = cx.new(|cx| {
        cx.observe_in(
            &drafts,
            window,
            |m: &mut MoveNotesDialogState, drafts, window, cx| {
                let key = m.moves.get(m.selected_idx).map(move_note_key);
                if m.comment_binding
                    .sync(&drafts, key, &m.comment_input, window, cx)
                {
                    m.status_msg = None;
                }
                cx.notify();
            },
        )
        .detach();
        let subscription = cx.subscribe(
            &comment_input,
            |m: &mut MoveNotesDialogState, field, event, cx| {
                if matches!(event, InputEvent::Change) {
                    m.status_msg = m.comment_binding.record_input(&field, &m.drafts, cx).err();
                    cx.notify();
                }
            },
        );
        MoveNotesDialogState {
            moves,
            selected_idx: initial_idx,
            imported: Vec::new(),
            drafts,
            saving: false,
            status_msg: None,
            board_view,
            comment_input,
            comment_binding: NoteEditorBinding::default(),
            _comment_subscription: subscription,
            tag_input,
            tag_styles: Vec::new(),
        }
    });

    if let Some(task) = crate::tokio_bridge::spawn_facade_read(cx, |facade| async move {
        facade.annotation_tag_styles().await
    }) {
        let picker_view = state.downgrade();
        cx.spawn(async move |cx| {
            if let Ok(Ok(names)) = task.await {
                let _ = picker_view.update(cx, |view, cx| {
                    view.tag_styles = names;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    load_move_notes_selection(&state, window, cx);

    let cfg = ModalConfig::new(UiText::formatted(
        "annotation",
        "moveNotesGame",
        [("game", game_no.into())],
    ))
    .size(ModalSize::ExtraWide);
    let body_state = state.clone();
    open_modal_dialog(
        window,
        cx,
        cfg,
        move |window: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            let locale = current_locale(cx);
            let picker = body_state.update(cx, |view, cx| {
                let selected = view
                    .moves
                    .get(view.selected_idx)
                    .map(move_note_key)
                    .and_then(|key| view.drafts.read(cx).get(key))
                    .map(|draft| draft.tags.clone())
                    .unwrap_or_default();
                edit_tag_cloud(
                    "move-notes-tag-cloud",
                    &view.tag_styles,
                    &selected,
                    view.saving,
                    |view, tag, _, cx| {
                        if let Some(key) = view.moves.get(view.selected_idx).map(move_note_key) {
                            view.status_msg = view
                                .drafts
                                .as_mut(cx)
                                .ensure_entry(key)
                                .toggle_tag(tag)
                                .err();
                        }
                    },
                    window,
                    cx,
                )
            });
            let s = body_state.read(cx);
            let cur_move = s.moves.get(s.selected_idx);
            let total = s.moves.len();
            let sel_idx = s.selected_idx;
            // Everything the window leaves after the dialog's title, padding and margins.
            let body_height =
                (window.viewport_size().height - px(140.0)).clamp(px(520.0), px(760.0));

            let move_list = div()
                .id("move-notes-dialog-list")
                .v_flex()
                .w(px(210.0))
                .max_h(body_height)
                .overflow_y_scroll()
                .gap(px(3.0))
                .pr(px(6.0))
                .border_r_1()
                .border_color(p.border)
                .children(s.moves.iter().enumerate().map(|(ix, mv)| {
                    let is_sel = ix == sel_idx;
                    let st = body_state.clone();
                    gpui_kit::base::Button::new(SharedString::from(format!("move-notes-item-{ix}")))
                        .justify_start()
                        .aria_selected(is_sel)
                        .px(px(6.0))
                        .py(px(4.0))
                        .rounded(px(4.0))
                        .bg(if is_sel { p.selected } else { p.surface })
                        .border_1()
                        .border_color(if is_sel { p.accent } else { p.border })
                        .cursor_pointer()
                        .text_micro()
                        .text_color(p.text)
                        .on_click(move |_, w, cx| {
                            st.update(cx, |m, cx| {
                                m.selected_idx = ix;
                                m.imported.clear();
                                m.status_msg = None;
                                cx.notify();
                            });
                            load_move_notes_selection(&st, w, cx);
                        })
                        .child(format!(
                            "#{} [{}] {}",
                            mv.move_no,
                            I18n::try_t(locale, "analysis-source", &mv.kind).unwrap_or(&mv.kind),
                            neondojo_i18n::localize_decision(locale, &mv.notation)
                        ))
                }));

            let right_detail = if let Some(mv) = cur_move {
                let st_save = body_state.clone();
                let st_tag = body_state.clone();
                let key = move_note_key(mv);
                let draft = s.drafts.read(cx).get(key);
                let tags = draft.map(|d| d.tags.clone()).unwrap_or_default();
                let saving = s.saving;
                let char_count = s.comment_input.read(cx).value().chars().count();
                let over_limit = char_count > MAX_COMMENT_CHARS;
                let tag_empty = s.tag_input.read(cx).value().trim().is_empty();
                let status = if over_limit {
                    Some(I18n::t(locale, "annotation", "commentTooLong").into())
                } else {
                    s.status_msg.as_ref().map(|message| message.resolve(cx))
                };
                let pid_copy = mv.position_id.clone();
                let board_height = px(250.0);

                let details = div()
                    .id("move-notes-detail-scroll")
                    .test_support()
                    .v_flex()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap(px(10.0))
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_label()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(format!(
                                        "{} · {} · {}",
                                        I18n::format(
                                            locale,
                                            "annotation",
                                            "event",
                                            &[
                                                ("number", mv.move_no.into()),
                                                ("total", total.into())
                                            ]
                                        ),
                                        I18n::try_t(locale, "analysis-source", &mv.kind)
                                            .unwrap_or(&mv.kind),
                                        neondojo_i18n::localize_decision(locale, &mv.notation)
                                    )),
                            )
                            .child(
                                div()
                                    .id("move-notes-pid-copy")
                                    .h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(4.0))
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(p.surface_alt)
                                    .border_1()
                                    .border_color(p.border)
                                    .cursor_pointer()
                                    .hover(move |style| style.bg(p.selected))
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                            pid_copy.clone(),
                                        ));
                                    })
                                    .child(
                                        div()
                                            .mono_font()
                                            .text_micro()
                                            .text_color(p.muted)
                                            .child(mv.position_id.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_start()
                            .flex_shrink_0()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("move-notes-board")
                                    .test_support()
                                    .w(px(390.0))
                                    .h(board_height)
                                    .flex_shrink_0()
                                    .rounded(px(8.0))
                                    .overflow_hidden()
                                    .border_1()
                                    .border_color(p.border)
                                    .child(s.board_view.clone()),
                            )
                            .child(
                                div()
                                    .id("move-notes-comment")
                                    .test_support()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        Textarea::new(&s.comment_input)
                                            .h(board_height)
                                            .aria_label(I18n::t(
                                                current_locale(cx),
                                                "annotation",
                                                "comment",
                                            ))
                                            .disabled(saving),
                                    ),
                            ),
                    )
                    .when(mv.kind == "cube", |el| {
                        el.child(super::rollouts::cube_button(
                            mv.id,
                            None,
                            current_locale(cx),
                        ))
                    })
                    .when(!s.imported.is_empty(), |el| {
                        el.child(
                            div()
                                .v_flex()
                                .gap(px(2.0))
                                .p(px(8.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(p.border)
                                .bg(p.surface_alt)
                                .child(
                                    div()
                                        .text_micro()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.muted)
                                        .child(I18n::t(locale, "analysis-source", "imported")),
                                )
                                .children(s.imported.iter().take(3).map(|rec| {
                                    div().text_micro().text_color(p.text).child(format!(
                                        "{} · {} ({})",
                                        rec.data.engine,
                                        rec.data.depth.as_deref().unwrap_or("—"),
                                        rec.data.method
                                    ))
                                })),
                        )
                    })
                    .child(
                        crate::ui::modal::dialog_card(p)
                            .gap(px(8.0))
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(Input::new(&s.tag_input).disabled(saving)),
                                    )
                                    .child(
                                        ActionButton::new("move-notes-add-tag")
                                            .icon(ActionIconName::Add)
                                            .label(I18n::t(
                                                current_locale(cx),
                                                "annotation",
                                                "addTag",
                                            ))
                                            .disabled(saving || tag_empty)
                                            .palette(p)
                                            .on_click(move |_, w, cx| {
                                                let raw = st_tag
                                                    .read(cx)
                                                    .tag_input
                                                    .read(cx)
                                                    .value()
                                                    .to_string();
                                                let tag_ent = st_tag.read(cx).tag_input.clone();
                                                st_tag.update(cx, |m, cx| {
                                                    let result = m
                                                        .drafts
                                                        .as_mut(cx)
                                                        .ensure_entry(key)
                                                        .add_tag(&raw);
                                                    if let Err(err) = result {
                                                        m.status_msg = Some(err);
                                                    }
                                                    cx.notify();
                                                });
                                                tag_ent
                                                    .update(cx, |inp, cx| inp.set_value("", w, cx));
                                            }),
                                    ),
                            )
                            .child(picker)
                            .when(!tags.is_empty(), |el| {
                                el.child(div().h_flex().flex_wrap().gap(px(4.0)).children(
                                    tags.iter().map(|tag| {
                                        tag_badge(tag, tag_color(&s.tag_styles, tag), p)
                                    }),
                                ))
                            }),
                    );

                div()
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .max_h(body_height)
                    .gap(px(10.0))
                    .child(details)
                    .child(
                        crate::ui::modal::dialog_footer_row(p)
                            .flex_shrink_0()
                            .justify_between()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_micro()
                                            .tabular_nums()
                                            .text_color(if over_limit {
                                                p.danger_text
                                            } else {
                                                p.muted
                                            })
                                            .child(format!("{char_count} / {MAX_COMMENT_CHARS}")),
                                    )
                                    .when_some(status, |row, msg| {
                                        row.child(
                                            div()
                                                .text_micro()
                                                .text_color(if over_limit {
                                                    p.danger_text
                                                } else {
                                                    p.muted
                                                })
                                                .child(msg),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        ActionButton::new("move-notes-close")
                                            .label(I18n::t(locale, "library", "close"))
                                            .disabled(saving)
                                            .palette(p)
                                            .on_click(|_, window, cx| {
                                                use gpui_kit::component::WindowExt;
                                                window.close_dialog(cx);
                                            }),
                                    )
                                    .child(
                                        ActionButton::new("move-notes-save")
                                            .icon(ActionIconName::Save)
                                            .label(I18n::t(
                                                current_locale(cx),
                                                "annotation",
                                                if saving { "saving" } else { "save" },
                                            ))
                                            .primary()
                                            .disabled(saving || over_limit)
                                            .palette(p)
                                            .on_click(move |_, _w, cx| {
                                                save_move_note_from_dialog(&st_save, key, cx);
                                            }),
                                    ),
                            ),
                    )
                    .into_any_element()
            } else {
                div()
                    .text_meta()
                    .text_color(p.muted)
                    .child(I18n::t(locale, "annotation", "noMoves"))
                    .into_any_element()
            };

            div()
                .id("move-notes-dialog-body")
                .test_support()
                .h_flex()
                .items_start()
                .gap(px(12.0))
                .child(move_list)
                .child(right_detail)
                .into_any_element()
        },
        None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        None,
    );
}

/// The note of a reviewed cube decision, as [`move_note_key`] identifies its move.
///
/// A skipped double has no move of its own. It shares the note of the checker
/// play after it, which belongs to the position.
pub(super) fn cube_note_key(cube: &ReviewDecision) -> Option<NoteTargetKey> {
    if matches!(cube.decision.played.as_str(), "no double" | "no_double") {
        let position = cube.review_position.as_ref()?;
        return (!position.id.is_nil()).then_some(NoteTargetKey {
            kind: AnnotationKind::Position,
            target_id: position.id,
        });
    }
    cube.move_id.map(|target_id| NoteTargetKey {
        kind: AnnotationKind::Move,
        target_id,
    })
}

fn move_note_key(mv: &StoredMove) -> NoteTargetKey {
    if mv.kind == "checker"
        && let Some(position_id) = mv.position_uuid
    {
        NoteTargetKey {
            kind: AnnotationKind::Position,
            target_id: position_id,
        }
    } else {
        NoteTargetKey {
            kind: AnnotationKind::Move,
            target_id: mv.id,
        }
    }
}

fn load_move_notes_selection(
    state: &Entity<MoveNotesDialogState>,
    window: &mut Window,
    cx: &mut App,
) {
    let (mv_opt, board_view, comment_input) = {
        let s = state.read(cx);
        (
            s.moves.get(s.selected_idx).cloned(),
            s.board_view.clone(),
            s.comment_input.clone(),
        )
    };
    let Some(mv) = mv_opt else {
        return;
    };

    let mut board_arr = [0i32; 26];
    for (dst, &src) in board_arr.iter_mut().zip(mv.board.iter()) {
        *dst = src;
    }
    let bp = BoardPosition {
        board: board_arr,
        player: u8::try_from(mv.player).unwrap_or(0).min(1),
        dice: mv
            .dice
            .iter()
            .filter_map(|&d| u8::try_from(d).ok())
            .collect(),
        gnubg_match_id: mv.gnubg_match_id.clone(),
        notation: mv.notation.clone(),
    };
    board_view.update(cx, |bv, cx| bv.set_position(bp, cx));

    let key = move_note_key(&mv);
    let move_id = mv.id;
    let drafts = state.read(cx).drafts.clone();
    state.update(cx, |m, cx| {
        m.comment_binding
            .sync(&drafts, Some(key), &comment_input, window, cx);
    });

    let Some(facade) = cx
        .try_global::<DesktopAppContext>()
        .and_then(|ctx| ctx.facade())
    else {
        return;
    };

    let read = TokioBridge::read(cx, move || async move {
        let ann = facade.get_annotations(key.kind, key.target_id).await?;
        let imported = facade
            .get_move_imported_analysis(move_id)
            .await
            .unwrap_or_default();
        Ok::<_, neondojo::domain_error::DomainError>((ann, imported))
    });

    let state_weak = state.downgrade();
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok((ann, imported))) = read.await else {
                return;
            };
            let _ = cx.update(|_window, cx| {
                let Some(st) = state_weak.upgrade() else {
                    return;
                };
                st.update(cx, |m, cx| {
                    m.drafts.as_mut(cx).merge_loaded(&ann);
                    if m.moves
                        .get(m.selected_idx)
                        .is_some_and(|mv| mv.id == move_id)
                    {
                        m.imported = imported;
                        cx.notify();
                    }
                });
            });
        })
        .detach();
}

fn save_move_note_from_dialog(
    state: &Entity<MoveNotesDialogState>,
    key: NoteTargetKey,
    cx: &mut App,
) {
    let Some(facade) = cx
        .try_global::<DesktopAppContext>()
        .and_then(|ctx| ctx.facade())
    else {
        return;
    };
    let comment_val = state.read(cx).comment_input.read(cx).value().to_string();
    let drafts = state.read(cx).drafts.clone();
    let submitted = drafts
        .as_mut(cx)
        .ensure_entry(key)
        .prepare_update(comment_val);
    let submitted = match submitted {
        Ok(update) => update,
        Err(error) => {
            state.update(cx, |m, cx| {
                m.status_msg = Some(error);
                cx.notify();
            });
            return;
        }
    };
    state.update(cx, |m, cx| {
        m.saving = true;
        cx.notify();
    });

    let write = TokioBridge::write(cx, move || super::state::save_note(facade, key, submitted));

    let state_weak = state.downgrade();
    cx.spawn(async move |cx| {
        let res = write.await;
        cx.update(|cx| {
            let status = match res {
                Ok(Ok((saved, submitted))) => {
                    drafts.as_mut(cx).mark_saved(&saved, &submitted);
                    (!drafts.read(cx).has_dirty(key))
                        .then(|| UiText::localized("annotation", "saved"))
                }
                Ok(Err(err)) => {
                    drafts.as_mut(cx).mark_conflict(key, &err);
                    Some(if err.kind == neondojo::domain_error::ErrorKind::Conflict {
                        UiText::localized("annotation", "draftConflict")
                    } else {
                        err.into()
                    })
                }
                Err(err) => Some(
                    neondojo_i18n::AppError::new("annotation", "saveInterrupted")
                        .with_diagnostic(err.to_string())
                        .into(),
                ),
            };
            let Some(st) = state_weak.upgrade() else {
                return;
            };
            st.update(cx, |m, cx| {
                m.saving = false;
                if m.moves
                    .get(m.selected_idx)
                    .is_some_and(|mv| move_note_key(mv) == key)
                {
                    m.status_msg = status;
                }
                cx.notify();
            });
        });
    })
    .detach();
}

// ── Cards Inspector Tab ──────────────────────────────────────────────────────

impl super::AnalysisWorkspace {
    pub(super) fn candidate_card_action(
        &self,
        cx: &gpui_kit::Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        if self.checker_subtab != super::state::CheckerSubTab::Candidates {
            return None;
        }
        let position_id = self.selected_checker_decision()?;
        let entity = cx.entity();
        let open_cards = entity.clone();
        Some(checker_card_button(
            &self.decks,
            self.selected_deck_id,
            self.cards_busy,
            std::rc::Rc::new(move |deck_id, _, cx| {
                entity.update(cx, |ws, cx| {
                    if ws.selected_checker_decision() == Some(position_id) && !ws.cards_busy {
                        ws.select_card_deck(deck_id);
                        ws.add_cards_to_selected_deck(true, cx);
                    }
                })
            }),
            std::rc::Rc::new(move |_, window, cx| {
                open_cards.update(cx, |ws, cx| {
                    ws.select_detail_tab(super::state::AnalysisDetailTab::Cards, window, cx);
                })
            }),
            cx,
        ))
    }
}

/// Add the reviewed decision to the named deck, or pick a different destination in place.
fn checker_card_button(
    decks: &[Deck],
    selected: Option<Uuid>,
    busy: bool,
    on_add: ActionCb<Uuid>,
    on_create: ClickCb,
    cx: &App,
) -> gpui_kit::AnyElement {
    use gpui_kit::component::{
        Disableable, Sizable,
        button::{Button, DropdownButton},
        menu::PopupMenuItem,
    };

    let locale = current_locale(cx);
    let Some(deck) = decks
        .iter()
        .find(|d| Some(d.id) == selected)
        .or_else(|| decks.first())
    else {
        return ActionButton::new("candidate-create-deck")
            .label(I18n::t(locale, "learning", "create"))
            .icon(ActionIconName::Cards)
            .tab_stop()
            .on_click(move |event, window, cx| on_create(event, window, cx))
            .into_any_element();
    };
    let deck_id = deck.id;
    let add = on_add.clone();
    let label = I18n::format(
        locale,
        "candidate",
        "addToNamedDeck",
        &[("name", deck.name.as_str().into())],
    );
    let button = Button::new("candidate-add-card")
        .label(label)
        .on_click(move |_, window, cx| add(deck_id, window, cx));
    if decks.len() == 1 {
        return button.small().disabled(busy).into_any_element();
    }
    let choices: Vec<_> = decks.iter().map(|d| (d.id, d.name.clone())).collect();
    DropdownButton::new("candidate-card-decks")
        .small()
        .button(button)
        .disabled(busy)
        .menu_accessibility_label(I18n::t(locale, "learning", "chooseDeck"))
        .dropdown_menu(move |menu, _, _| {
            choices.iter().fold(
                menu.scrollable(true)
                    .label(I18n::t(locale, "deck-library", "addCards")),
                |menu, (id, name)| {
                    let id = *id;
                    let add = on_add.clone();
                    menu.item(
                        PopupMenuItem::new(name.clone())
                            .checked(id == deck_id)
                            .on_click(move |_, window, cx| add(id, window, cx)),
                    )
                },
            )
        })
        .into_any_element()
}

#[derive(Clone)]
pub struct CardsCallbacks {
    pub on_create_deck: ClickCb,
    pub on_add_current_position: ClickCb,
    pub on_add_match_errors: ClickCb,
    pub on_refresh_suggestions: ClickCb,
    pub on_toggle_suggestion: ActionCb<SuggestionReference>,
    pub on_save_selected_suggestions: ClickCb,
    pub on_toggle_hide_in_deck: ActionCb<bool>,
    pub on_open_suggestion: ActionCb<SuggestionReference>,
}

pub struct CardsViewProps<'a> {
    pub can_add_cube: bool,
    pub deck_picker: gpui_kit::AnyElement,
    pub selected_deck_id: Option<Uuid>,
    pub new_deck_input: &'a Entity<InputState>,
    pub position: Option<&'a Position>,
    pub source_available: bool,
    pub busy: bool,
    pub status_message: Option<&'a UiText>,
    pub suggestions: Option<&'a CardSuggestions>,
    pub suggestions_loading: bool,
    pub selected_suggestions: &'a BTreeSet<SuggestionReference>,
    pub suggestion_boards: &'a HashMap<SuggestionReference, Entity<BoardView>>,
    pub hide_in_deck: bool,
    pub callbacks: CardsCallbacks,
    pub palette: NeonPalette,
}

/// Renders the Cards inspector tab (`AddCardsPanel` + `CardSuggestionsPanel` with mini `BoardView`s).
pub fn render_cards_inspector(props: CardsViewProps<'_>, cx: &App) -> impl IntoElement {
    let locale = current_locale(cx);
    let p = props.palette;

    let on_create = props.callbacks.on_create_deck.clone();
    let on_add_pos = props.callbacks.on_add_current_position.clone();
    let on_add_err = props.callbacks.on_add_match_errors.clone();
    let on_refresh_sug = props.callbacks.on_refresh_suggestions.clone();
    let on_save_sug = props.callbacks.on_save_selected_suggestions.clone();

    let deck_picker = div()
        .v_flex()
        .gap(px(6.0))
        .p(px(10.0))
        .rounded(px(6.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .text_label()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(I18n::t(locale, "deck-library", "addCards")),
        )
        .when_some(props.position, |el, pos| {
            el.child(
                div()
                    .text_meta()
                    .text_color(p.muted)
                    .child(position_caption(pos, cx)),
            )
        })
        .child(props.deck_picker)
        .child(
            div()
                .h_flex()
                .items_center()
                .gap(px(6.0))
                .child(div().flex_1().child(Input::new(props.new_deck_input)))
                .child(
                    ActionButton::new("cards-create-deck-btn")
                        .label(I18n::t(locale, "learning", "create"))
                        .icon(ActionIconName::Add)
                        .disabled(props.busy)
                        .palette(p)
                        .on_click(move |ev, w, cx| on_create(ev, w, cx)),
                ),
        )
        .child(
            div()
                .h_flex()
                .flex_wrap()
                .gap(px(6.0))
                .child(
                    ActionButton::new("cards-add-current-position")
                        .label(I18n::t(locale, "learning", "addPosition"))
                        .icon(ActionIconName::Cards)
                        .primary()
                        .disabled(
                            props.busy
                                || (props.position.is_none() && !props.can_add_cube)
                                || props.selected_deck_id.is_none(),
                        )
                        .palette(p)
                        .on_click(move |ev, w, cx| on_add_pos(ev, w, cx)),
                )
                .when(props.source_available, |el| {
                    el.child(
                        ActionButton::new("cards-add-match-errors")
                            .label(I18n::t(locale, "learning", "addErrors"))
                            .icon(ActionIconName::Deck)
                            .disabled(props.busy || props.selected_deck_id.is_none())
                            .palette(p)
                            .on_click(move |ev, w, cx| on_add_err(ev, w, cx)),
                    )
                }),
        )
        .when_some(props.status_message, |el, msg| {
            el.child(
                div()
                    .text_meta()
                    .text_color(p.accent)
                    .child(msg.resolve(cx)),
            )
        });

    // CardSuggestionsPanel with mini BoardView previews
    let mut suggestions_box = div()
        .id("analysis-card-suggestions-panel")
        .test_support()
        .v_flex()
        .gap(px(8.0))
        .p(px(10.0))
        .rounded(px(6.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(I18n::t(locale, "card-suggestion", "suggest")),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child({
                            let on_hide = props.callbacks.on_toggle_hide_in_deck.clone();
                            gpui_kit::component::switch::Switch::new("cards-hide-in-deck-toggle")
                                .label(I18n::t(locale, "card-suggestion", "hideInDeck"))
                                .checked(props.hide_in_deck)
                                .on_change(move |&checked, w, cx| on_hide(checked, w, cx))
                        })
                        .child(
                            ActionButton::new("cards-refresh-suggestions")
                                .label(I18n::t(locale, "card-suggestion", "refresh"))
                                .icon(ActionIconName::Refresh)
                                .disabled(
                                    props.suggestions_loading || props.selected_deck_id.is_none(),
                                )
                                .palette(p)
                                .on_click(move |ev, w, cx| on_refresh_sug(ev, w, cx)),
                        )
                        .when(!props.selected_suggestions.is_empty(), |el| {
                            el.child(
                                ActionButton::new("cards-save-suggestions")
                                    .label(format!(
                                        "{} ({})",
                                        I18n::t(locale, "card-suggestion", "add"),
                                        props.selected_suggestions.len()
                                    ))
                                    .primary()
                                    .disabled(props.busy)
                                    .palette(p)
                                    .on_click(move |ev, w, cx| on_save_sug(ev, w, cx)),
                            )
                        }),
                ),
        );

    if props.suggestions_loading {
        suggestions_box =
            suggestions_box.child(div().text_meta().text_color(p.muted).child(I18n::t(
                locale,
                "card-suggestion",
                "loading",
            )));
    } else if let Some(sug) = props.suggestions {
        if !sug.has_analysis {
            suggestions_box =
                suggestions_box.child(div().text_meta().text_color(p.muted).child(I18n::t(
                    locale,
                    "card-suggestion",
                    "noAnalysis",
                )));
        } else if sug.items.is_empty() {
            suggestions_box =
                suggestions_box.child(div().text_meta().text_color(p.muted).child(I18n::t(
                    locale,
                    "card-suggestion",
                    "empty",
                )));
        } else {
            let visible_items: Vec<&CardSuggestion> = sug
                .items
                .iter()
                .filter(|item| !props.hide_in_deck || !item.in_deck)
                .collect();
            if visible_items.is_empty() {
                suggestions_box =
                    suggestions_box.child(div().text_meta().text_color(p.muted).child(I18n::t(
                        locale,
                        "card-suggestion",
                        "allInDeck",
                    )));
            } else {
                suggestions_box = suggestions_box.children(
                    visible_items.into_iter().enumerate().map(|(ix, item)| {
                        render_suggestion_card_row(
                            ix,
                            item,
                            props.selected_suggestions.contains(&item.reference),
                            props.suggestion_boards.get(&item.reference),
                            &props.callbacks,
                            p,
                            cx,
                        )
                    }),
                );
            }
        }
    } else {
        suggestions_box =
            suggestions_box.child(div().text_meta().text_color(p.muted).child(I18n::t(
                locale,
                "card-suggestion",
                "previewHint",
            )));
    }

    div()
        .id("analysis-cards-inspector")
        .test_support()
        .v_flex()
        .gap(px(10.0))
        .child(deck_picker)
        .when(props.source_available, |el| el.child(suggestions_box))
}

fn render_suggestion_card_row(
    ix: usize,
    item: &CardSuggestion,
    checked: bool,
    mini_board: Option<&Entity<BoardView>>,
    callbacks: &CardsCallbacks,
    p: NeonPalette,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let r = item.reference;
    let on_toggle = callbacks.on_toggle_suggestion.clone();
    let on_open = callbacks.on_open_suggestion.clone();

    let caption = format!(
        "{} · {}",
        I18n::format(
            locale,
            "card-suggestion",
            "decision",
            &[
                ("game", r.game_no.into()),
                ("decision", r.decision_no.into())
            ]
        ),
        item.player_name
    );
    let content = div()
        .h_flex()
        .items_center()
        .gap(px(10.0))
        .when_some(mini_board, |el, bv| {
            el.child(
                div()
                    .w(px(136.0))
                    .h(px(94.0))
                    .flex_shrink_0()
                    .rounded(px(4.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(p.border)
                    .child(bv.clone()),
            )
        })
        .child(
            div()
                .v_flex()
                .flex_1()
                .gap(px(3.0))
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_label()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(caption.clone()),
                        )
                        .child(
                            div()
                                .text_micro()
                                .tabular_nums()
                                .text_color(p.danger_text)
                                .child(format!(
                                    "-{}",
                                    format_decimal(locale, item.equity_loss, 3, 3)
                                )),
                        ),
                )
                .child(div().text_micro().text_color(p.muted).child({
                    let mut labels = vec![
                        mistake_kind_label(locale, item.mistake_kind),
                        game_plan_label(locale, item.game_plan),
                    ];
                    if item.in_deck {
                        labels.push(I18n::t(locale, "card-suggestion", "inDeck"));
                    }
                    labels.join(" · ")
                })),
        )
        .child(
            ActionButton::new(SharedString::from(format!("card-suggestion-open-{ix}")))
                .label(I18n::t(locale, "card-suggestion", "openOnBoard"))
                .icon(ActionIconName::Open)
                .palette(p)
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on_open(r, w, cx);
                }),
        );
    gpui_kit::component::checkbox::Checkbox::new(SharedString::from(format!(
        "card-suggestion-{ix}"
    )))
    .accessibility_label(caption)
    .checked(checked)
    .p(px(8.0))
    .rounded(px(6.0))
    .bg(if checked { p.selected } else { p.surface_alt })
    .border_1()
    .border_color(if checked { p.accent } else { p.border })
    .on_change(move |_, w, cx| on_toggle(r, w, cx))
    .child(content)
}
