use super::{LibraryWorkspace, state::can_show_match_pr};
use crate::ui::choice::ChoiceGroup;
use crate::{
    events::ChangedMatches,
    i18n::current_locale,
    theme::{NeonTheme, NeonTypographyExt},
    tokio_bridge::TokioBridge,
    ui::{
        action_button::ActionButton,
        banners::{BannerKind, StatusBanner},
        icons::ActionIconName,
        modal::{
            ModalBusyLock, ModalConfig, ModalSize, dialog_footer_row, dialog_section_card,
            open_modal_dialog,
        },
        tags::{TagEditor, new_tag_input, render_tag_editor, tag_lines},
    },
};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    Window,
    base::{Disableable, StyledExt},
    component::{
        WindowExt,
        checkbox::Checkbox,
        input::{Input, InputState, Textarea, TextareaState},
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::annotations::AnnotationTagStyle;
use neondojo::databases::{
    DatabaseMatch, METADATA_RESULT_STATES, MatchEdit, MatchEditTarget, MatchTagEdit,
};
use neondojo::facade::BackendFacade;
use neondojo_i18n::{I18n, Locale, Param};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Field {
    Name,
    White,
    Black,
    Played,
    Event,
    Round,
    Place,
    ResultState,
    WhiteScore,
    BlackScore,
    WhitePr,
    BlackPr,
    Comment,
    Tags,
    AddTags,
    RemoveTags,
}

use Field::*;

const FIELD_SECTIONS: &[(&str, &[&[Field]])] = &[
    ("match", &[&[Name], &[White, Black]]),
    ("tournament", &[&[Played, Event], &[Round, Place]]),
    (
        "result",
        &[
            &[WhiteScore, BlackScore],
            &[ResultState],
            &[WhitePr, BlackPr],
        ],
    ),
    ("comment", &[&[Comment]]),
];

impl Field {
    fn label(self) -> &'static str {
        match self {
            Name => "matchName",
            White => "white",
            Black => "black",
            Played => "played",
            Event => "tournament",
            Round => "round",
            Place => "place",
            ResultState => "result",
            WhiteScore => "editWhiteScore",
            BlackScore => "editBlackScore",
            WhitePr => "editWhitePr",
            BlackPr => "editBlackPr",
            Comment => "comment",
            Tags => "tags",
            AddTags => "addTags",
            RemoveTags => "removeTags",
        }
    }

    fn input_id(self) -> &'static str {
        match self {
            Name => "library-meta-name",
            White => "library-meta-white",
            Black => "library-meta-black",
            Played => "library-meta-date",
            Event => "library-meta-tournament",
            Round => "library-meta-round",
            Place => "library-meta-place",
            ResultState => "library-edit-result-group",
            WhiteScore => "library-meta-white-score",
            BlackScore => "library-meta-black-score",
            WhitePr => "library-meta-white-pr",
            BlackPr => "library-meta-black-pr",
            Comment => "library-meta-comment",
            Tags => "library-meta-tags",
            AddTags => "library-meta-add-tags",
            RemoveTags => "library-meta-remove-tags",
        }
    }

    fn initial(self, row: &DatabaseMatch) -> String {
        match self {
            Name => row.display_name.clone(),
            White => row.white.clone(),
            Black => row.black.clone(),
            Played => row
                .played_on
                .map(|date| date.to_string())
                .unwrap_or_default(),
            Event => row.tournament.clone().unwrap_or_default(),
            Round => row.round.clone().unwrap_or_default(),
            Place => row.place.clone().unwrap_or_default(),
            ResultState => row.result_state.clone(),
            WhiteScore => row
                .white_score
                .map(|score| score.to_string())
                .unwrap_or_default(),
            BlackScore => row
                .black_score
                .map(|score| score.to_string())
                .unwrap_or_default(),
            WhitePr => row
                .white_pr_override
                .map(|pr| pr.to_string())
                .unwrap_or_default(),
            BlackPr => row
                .black_pr_override
                .map(|pr| pr.to_string())
                .unwrap_or_default(),
            Comment => row.comment.clone(),
            Tags => row.tags.join("\n"),
            AddTags | RemoveTags => String::new(),
        }
    }
}

enum Editor {
    Text(Entity<InputState>),
    Multiline(Entity<TextareaState>),
    Result(String),
}

impl Editor {
    fn value(&self, cx: &App) -> String {
        match self {
            Self::Text(input) => input.read(cx).value().to_string(),
            Self::Multiline(input) => input.read(cx).value().to_string(),
            Self::Result(value) => value.clone(),
        }
    }
}

struct FieldDraft {
    editor: Editor,
    initial: String,
    apply: bool,
    editable: bool,
}

struct MatchDraft {
    targets: Vec<MatchEditTarget>,
    fields: BTreeMap<Field, FieldDraft>,
    live: bool,
    rated: bool,
}

impl MatchDraft {
    fn new(rows: Vec<DatabaseMatch>, window: &mut Window, cx: &mut App) -> Self {
        let single = (rows.len() == 1).then(|| &rows[0]);
        let live = rows.iter().any(|row| {
            row.play_paused
                || (row.play_session_id.is_some()
                    && row.play_phase.as_deref() != Some("match_over")
                    && !(row.match_length == 0 && row.play_phase.as_deref() == Some("game_over")))
        });
        let rated = rows.iter().all(can_show_match_pr);
        let mut fields = BTreeMap::new();
        for field in FIELD_SECTIONS
            .iter()
            .flat_map(|(_, rows)| rows.iter().flat_map(|row| row.iter().copied()))
            .chain([Tags, AddTags, RemoveTags])
        {
            let present = match field {
                Tags => single.is_some(),
                AddTags | RemoveTags => single.is_none(),
                _ => true,
            };
            if !present {
                continue;
            }
            let initial = single.map(|row| field.initial(row)).unwrap_or_default();
            let editor = match field {
                ResultState => Editor::Result(initial.clone()),
                Tags | AddTags | RemoveTags => {
                    Editor::Multiline(new_tag_input(initial.clone(), window, cx))
                }
                Comment => Editor::Multiline(cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .rows(3)
                        .default_value(initial.clone())
                })),
                _ => Editor::Text(cx.new(|cx| {
                    let placeholder = match field {
                        Played => {
                            I18n::t(current_locale(cx), "library", "playedOnPlaceholder").to_owned()
                        }
                        WhitePr | BlackPr => {
                            let calculated = single.and_then(|row| {
                                if field == WhitePr {
                                    row.white_pr.filter(|_| row.white_pr_override.is_none())
                                } else {
                                    row.black_pr.filter(|_| row.black_pr_override.is_none())
                                }
                            });
                            let label = I18n::t(current_locale(cx), "library", "calculatedPr");
                            calculated
                                .map_or_else(|| label.to_owned(), |pr| format!("{label} ({pr:.2})"))
                        }
                        _ => String::new(),
                    };
                    InputState::new(window, cx)
                        .placeholder(placeholder)
                        .default_value(initial.clone())
                })),
            };
            let editable = match field {
                White | Black | ResultState | WhiteScore | BlackScore => !live,
                WhitePr | BlackPr => rated,
                _ => true,
            };
            fields.insert(
                field,
                FieldDraft {
                    editor,
                    initial,
                    apply: false,
                    editable,
                },
            );
        }
        Self {
            targets: rows.iter().map(MatchEditTarget::from).collect(),
            fields,
            live,
            rated,
        }
    }

    fn is_bulk(&self) -> bool {
        self.targets.len() > 1
    }

    fn patch(&self, locale: Locale, cx: &App) -> Result<MatchEdit, &'static str> {
        let value = |key| {
            let field = &self.fields[&key];
            let value = field.editor.value(cx);
            let changed = if self.is_bulk() {
                field.apply
            } else {
                value != field.initial
            };
            (field.editable && changed).then_some(value)
        };
        let optional =
            |key| value(key).map(|s| (!s.trim().is_empty()).then(|| s.trim().to_owned()));
        let date = optional(Played)
            .map(|s| s.map(|s| s.parse()).transpose())
            .transpose()
            .map_err(|_| I18n::t(locale, "library", "playedOnInvalid"))?;
        let score = |key| {
            optional(key)
                .map(|s| {
                    s.map(|s| {
                        s.parse::<i32>()
                            .ok()
                            .filter(|v| *v >= 0)
                            .ok_or_else(|| I18n::t(locale, "library", "scoresWholeNumbers"))
                    })
                    .transpose()
                })
                .transpose()
        };
        let pr = |key| {
            optional(key)
                .map(|s| {
                    s.map(|s| {
                        s.replace(',', ".")
                            .parse::<f64>()
                            .ok()
                            .filter(|v| v.is_finite() && *v >= 0.0)
                            .ok_or_else(|| I18n::t(locale, "library", "editPrInvalid"))
                    })
                    .transpose()
                })
                .transpose()
        };
        let tags = if self.is_bulk() {
            let add = tag_lines(&self.fields[&AddTags].editor.value(cx));
            let remove = tag_lines(&self.fields[&RemoveTags].editor.value(cx));
            (!add.is_empty() || !remove.is_empty()).then_some(MatchTagEdit::Modify { add, remove })
        } else {
            value(Tags).map(|tags| MatchTagEdit::Replace(tag_lines(&tags)))
        };
        Ok(MatchEdit {
            review_state: None,
            display_name: value(Name),
            white: value(White),
            black: value(Black),
            played_on: date,
            tournament: optional(Event),
            round: optional(Round),
            place: optional(Place),
            result_state: value(ResultState),
            white_score: score(WhiteScore)?,
            black_score: score(BlackScore)?,
            white_pr: pr(WhitePr)?,
            black_pr: pr(BlackPr)?,
            comment: value(Comment),
            tags,
        })
    }
}

struct MatchEditorView {
    workspace: Entity<LibraryWorkspace>,
    facade: BackendFacade,
    draft: Option<MatchDraft>,
    tag_styles: Vec<AnnotationTagStyle>,
    busy: ModalBusyLock,
    error: Option<SharedString>,
}

impl MatchEditorView {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.draft.as_ref().filter(|_| !self.busy.is_busy_cx(cx)) else {
            return;
        };
        let locale = current_locale(cx);
        let edit = match draft.patch(locale, cx) {
            Ok(edit) if edit == MatchEdit::default() => {
                window.close_dialog(cx);
                return;
            }
            Ok(edit) => edit,
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
                return;
            }
        };
        let targets = draft.targets.clone();
        let facade = self.facade.clone();
        self.error = None;
        let task = TokioBridge::write(cx, move || async move {
            facade.edit_matches(targets, edit).await
        });
        self.busy
            .run_task(
                task,
                window,
                cx,
                |view: &mut Self, result, window, cx| match result {
                    Ok(ids) => {
                        view.workspace.update(cx, |workspace, cx| {
                            workspace.on_library_mutation_completed(ChangedMatches::Some(ids), cx);
                        });
                        window.close_dialog(cx);
                    }
                    Err(failure) => view.error = Some(failure.message),
                },
            )
            .detach();
    }

    fn render_field(&self, key: Field, field: &FieldDraft, cx: &mut Context<Self>) -> AnyElement {
        let bulk = self.draft.as_ref().is_some_and(MatchDraft::is_bulk);
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let label = I18n::t(locale, "library", key.label());
        let busy = self.busy.is_busy_cx(cx);
        let needs_opt_in = bulk;
        let disabled = busy || !field.editable || (needs_opt_in && !field.apply);
        let heading = if needs_opt_in {
            Checkbox::new(SharedString::from(format!("{}-apply", key.input_id())))
                .label(label)
                .checked(field.apply)
                .disabled(busy || !field.editable)
                .on_change(cx.listener(move |view, checked: &bool, _, cx| {
                    if let Some(field) = view
                        .draft
                        .as_mut()
                        .and_then(|draft| draft.fields.get_mut(&key))
                    {
                        field.apply = *checked;
                        if *checked
                            && let Editor::Result(value) = &mut field.editor
                            && value.is_empty()
                        {
                            *value = "unknown".into();
                        }
                        cx.notify();
                    }
                }))
                .into_any_element()
        } else {
            div()
                .text_label()
                .text_color(p.muted)
                .child(label)
                .into_any_element()
        };
        let editor = match &field.editor {
            Editor::Text(state) => div()
                .when(
                    matches!(key, Played | WhiteScore | BlackScore | WhitePr | BlackPr),
                    |el| el.mono_font(),
                )
                .child(
                    Input::new(state)
                        .id(key.input_id())
                        .aria_label(label)
                        .disabled(disabled),
                )
                .into_any_element(),
            Editor::Multiline(state) => Textarea::new(state)
                .accessibility_id(key.input_id())
                .aria_label(label)
                .disabled(disabled)
                .into_any_element(),
            Editor::Result(value) => div()
                .min_h(px(32.0))
                .h_flex()
                .items_center()
                .child(
                    ChoiceGroup::new(key.input_id())
                        .flex_none()
                        .selected_index(
                            METADATA_RESULT_STATES
                                .iter()
                                .position(|&state| state == value),
                        )
                        .children(METADATA_RESULT_STATES.map(|key| I18n::t(locale, "library", key)))
                        .disabled(disabled)
                        .on_change(cx.listener(move |view, &index: &usize, _, cx| {
                            if let Some(field) = view
                                .draft
                                .as_mut()
                                .and_then(|draft| draft.fields.get_mut(&ResultState))
                            {
                                field.editor =
                                    Editor::Result(METADATA_RESULT_STATES[index].to_owned());
                                cx.notify();
                            }
                        })),
                )
                .into_any_element(),
        };
        div()
            .v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(4.0))
            .when(bulk || key != Comment, |field| field.child(heading))
            .child(editor)
            .into_any_element()
    }
}

impl Render for MatchEditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let t = |key| I18n::t(locale, "library", key);
        let p = NeonTheme::current_palette(cx);
        let busy = self.busy.is_busy_cx(cx);
        let bulk_applied = self.draft.as_ref().and_then(|draft| {
            (draft.targets.len() > 1).then(|| {
                let n = draft.fields.values().filter(|field| field.apply).count();
                SharedString::from(I18n::format(
                    locale,
                    "library",
                    "selected",
                    &[("count", Param::from(n))],
                ))
            })
        });
        let footer = dialog_footer_row(p)
            .when_some(bulk_applied, |row, badge| {
                row.justify_between().child(
                    div()
                        .text_meta()
                        .tabular_nums()
                        .text_color(p.muted)
                        .child(badge),
                )
            })
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("library-edit-match-cancel")
                            .label(t("cancel"))
                            .disabled(busy)
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("library-edit-match-save")
                            .icon(ActionIconName::Save)
                            .label(t("save"))
                            .shortcut("Cmd+Enter")
                            .primary()
                            .disabled(busy || self.draft.is_none())
                            .palette(p)
                            .on_click(cx.listener(|view, _, window, cx| view.submit(window, cx))),
                    ),
            );

        let mut body = div()
            .id("library-match-editor-fields")
            .test_support()
            .v_flex()
            .gap(px(10.0))
            .max_h((window.viewport_size().height - px(240.0)).max(px(180.0)))
            .overflow_y_scroll();
        if let Some(draft) = &self.draft {
            for &(section_key, rows) in FIELD_SECTIONS {
                let mut card = dialog_section_card(t(section_key), None, p);
                let mut has_any = false;
                for &keys in rows {
                    let present: Vec<_> = keys
                        .iter()
                        .filter_map(|&key| draft.fields.get(&key).map(|field| (key, field)))
                        .collect();
                    if present.is_empty() {
                        continue;
                    }
                    has_any = true;
                    let mut row = div().h_flex().items_start().gap(px(12.0)).flex_none();
                    for (key, field) in present {
                        row = row.child(self.render_field(key, field, cx));
                    }
                    card = card.child(row);
                }
                if section_key == "result" {
                    card = card
                        .when(draft.live, |el| {
                            el.child(
                                div()
                                    .text_meta()
                                    .text_color(p.muted)
                                    .child(t("editLiveMatchHint")),
                            )
                        })
                        .when(!draft.rated, |el| {
                            el.child(
                                div()
                                    .text_meta()
                                    .text_color(p.muted)
                                    .child(t("editPrUnavailable")),
                            )
                        });
                }
                if has_any {
                    body = body.child(card);
                }
            }
            let mut tags = div().h_flex().items_start().gap(px(12.0)).flex_none();
            for (key, cloud_id) in [
                (Tags, "library-edit-tags-picker"),
                (AddTags, "library-edit-add-tags-picker"),
                (RemoveTags, "library-edit-remove-tags-picker"),
            ] {
                if let Some(FieldDraft {
                    editor: Editor::Multiline(input),
                    ..
                }) = draft.fields.get(&key)
                {
                    tags = tags.child(
                        render_tag_editor(
                            TagEditor {
                                title: t(key.label()),
                                input,
                                input_id: key.input_id(),
                                cloud_id,
                                styles: &self.tag_styles,
                                disabled: busy,
                            },
                            window,
                            cx,
                        )
                        .min_w_0()
                        .flex_1(),
                    );
                }
            }
            body = body.child(tags);
        } else if busy {
            body = body.child(div().text_meta().text_color(p.muted).child(t("loading")));
        }
        div()
            .id("library-edit-match-modal")
            .test_support()
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.platform && event.keystroke.key == "enter" {
                    cx.stop_propagation();
                    view.submit(window, cx);
                }
            }))
            .v_flex()
            .gap(px(12.0))
            .when_some(self.error.clone(), |el, error| {
                el.child(
                    StatusBanner::new("library-edit-match-error", BannerKind::Error, error)
                        .palette(p),
                )
            })
            .child(body)
            .child(footer)
    }
}

impl LibraryWorkspace {
    pub(super) fn open_match_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows: Vec<_> = self
            .selection
            .items()
            .iter()
            .map(super::state::clone_database_match)
            .collect();
        self.open_match_editor_for_matches(rows, window, cx);
    }

    pub(super) fn open_match_editor_for_matches(
        &mut self,
        rows: Vec<DatabaseMatch>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        if rows.is_empty() || rows.iter().any(|row| !row.source_available) {
            return;
        }
        let ids = rows.iter().map(|row| row.id).collect::<Vec<_>>();
        let count = ids.len();
        let locale = current_locale(cx);
        let busy = ModalBusyLock::new_entity(true, cx);
        let workspace = cx.entity();
        let view = cx.new(|_| MatchEditorView {
            workspace,
            facade: facade.clone(),
            draft: None,
            tag_styles: Vec::new(),
            busy: busy.clone(),
            error: None,
        });
        let config = if count == 1 {
            ModalConfig::new(I18n::t(locale, "library", "editMatch"))
                .subtitle(rows[0].display_name.clone())
        } else {
            ModalConfig::new(I18n::format(
                locale,
                "library",
                "editMatches",
                &[("count", Param::from(count as i64))],
            ))
            .subtitle(I18n::t(locale, "library", "editMatchesHint"))
        }
        .size(ModalSize::Wide)
        .busy_lock(busy);

        let body = view.clone();
        open_modal_dialog(
            window,
            cx,
            config,
            move |_, _| body.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> AnyElement>,
            None,
        );

        let task = TokioBridge::read(cx, move || async move {
            let (rows, styles) = tokio::join!(
                facade.get_match_edit_rows(ids),
                facade.annotation_tag_styles()
            );
            rows.map(|rows| (rows, styles.unwrap_or_default()))
        });
        view.update(cx, |view, cx| {
            view.busy
                .run_task(
                    task,
                    window,
                    cx,
                    |view: &mut MatchEditorView, result, window, cx| match result {
                        Ok((rows, tag_styles)) => {
                            let draft = MatchDraft::new(rows, window, cx);
                            for key in [Tags, AddTags, RemoveTags] {
                                if let Some(FieldDraft {
                                    editor: Editor::Multiline(input),
                                    ..
                                }) = draft.fields.get(&key)
                                {
                                    cx.observe(input, |_, _, cx| cx.notify()).detach();
                                }
                            }
                            view.draft = Some(draft);
                            view.tag_styles = tag_styles;
                        }
                        Err(failure) => view.error = Some(failure.message),
                    },
                )
                .detach();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn an_interrupted_save_unlocks_the_match_editor(cx: &mut gpui_kit::TestAppContext) {
        let (window, workspace, facade) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            crate::i18n::set_locale(Locale::De, cx);
            let (window, workspace) =
                gpui_kit::open_window(Default::default(), cx, |window, cx| {
                    cx.new(|cx| LibraryWorkspace::new(window, cx))
                })
                .unwrap();
            let facade = crate::app_context::connect_interrupted_test_backend(cx);
            (window, workspace, facade)
        });
        let view = cx
            .update_window(window, |_, window, cx| {
                let id = uuid::Uuid::new_v4();
                let row = super::super::tests::sample_match(id, 1, uuid::Uuid::new_v4());
                let draft = MatchDraft::new(vec![row], window, cx);
                let Editor::Text(name) = &draft.fields[&Name].editor else {
                    panic!("the match name is a text field");
                };
                name.update(cx, |input, cx| input.set_value("Renamed", window, cx));
                let busy = ModalBusyLock::new_entity(false, cx);
                let view = cx.new(|_| MatchEditorView {
                    workspace,
                    facade,
                    draft: Some(draft),
                    tag_styles: Vec::new(),
                    busy,
                    error: None,
                });
                view.update(cx, |view, cx| view.submit(window, cx));
                assert!(view.read(cx).busy.is_busy_cx(cx));
                view
            })
            .unwrap();
        cx.run_until_parked();
        cx.read(|cx| {
            let view = view.read(cx);
            assert!(!view.busy.is_busy_cx(cx));
            assert!(view.draft.is_some());
            assert_eq!(
                view.error.as_deref(),
                Some(I18n::t(Locale::De, "app", "error.taskInterrupted"))
            );
        });
    }
}
