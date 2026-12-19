//! Mac-local assessment instructions use the normal Settings draft guard.
//! Switching the selected entry keeps edits to the other entries in the draft.
use super::{GuardedDestination, SettingsDialogView, provider::write_local_file};
use crate::{
    i18n::current_locale,
    theme::{NeonPalette, NeonTypographyExt},
    ui::{
        action_button::ActionButton,
        icons::ActionIconName,
        searchable_select::searchable_select,
        text_nav::{TextNavBar, TextNavDensity, TextNavItem},
    },
};
use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, PromptButton,
    PromptLevel, SharedString, Styled, Subscription, TestSupportExt, Window,
    base::StyledExt,
    component::{
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        searchable_list::SearchableListItem,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::{
    facade::BackendFacade,
    match_assessment::{AssessmentPrompt, AssessmentPrompts, BASE_SYSTEM_PROMPT},
};
use neondojo_i18n::{I18n, Param, format_uint};
use uuid::Uuid;

#[derive(Clone, Default)]
pub(super) struct PromptDraft {
    saved: Option<AssessmentPrompts>,
    current: Option<AssessmentPrompts>,
}

impl std::fmt::Debug for PromptDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PromptDraft")
            .field("dirty", &self.dirty())
            .finish_non_exhaustive()
    }
}

impl PromptDraft {
    pub(super) fn new(facade: Option<&BackendFacade>) -> Self {
        let saved = facade.map_or_else(
            || Some(AssessmentPrompts::default()),
            |f| f.state().assessment_prompts().as_deref().cloned(),
        );
        Self {
            current: saved.clone(),
            saved,
        }
    }

    pub(super) fn dirty(&self) -> bool {
        self.current != self.saved
    }

    pub(super) fn valid(&self) -> bool {
        self.current.as_ref().is_none_or(AssessmentPrompts::valid)
    }

    pub(super) fn discard(&mut self) {
        self.current.clone_from(&self.saved);
    }

    fn active(&self) -> Option<&AssessmentPrompt> {
        self.current.as_ref()?.active()
    }

    fn active_mut(&mut self) -> Option<&mut AssessmentPrompt> {
        let library = self.current.as_mut()?;
        library.entries.get_mut(library.selected)
    }
}

pub(super) struct PromptInputs {
    show_prompts: bool,
    show_base_prompt: bool,
    name: Entity<InputState>,
    text: Entity<TextareaState>,
}

impl PromptInputs {
    pub(super) fn new(
        draft: &PromptDraft,
        subscriptions: &mut Vec<Subscription>,
        window: &mut Window,
        cx: &mut Context<SettingsDialogView>,
    ) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(draft.active().map(|p| p.name.clone()).unwrap_or_default())
        });
        let rows = ((f32::from(window.viewport_size().height) - 480.0) / 21.0).clamp(7.0, 16.0);
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(rows as usize)
                .default_value(draft.active().map(|p| p.text.clone()).unwrap_or_default())
        });
        subscriptions.push(cx.subscribe(&name, |view, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(prompt) = view.draft.prompts.active_mut()
            {
                prompt.name = input.read(cx).value().to_string();
                cx.notify();
            }
        }));
        subscriptions.push(cx.subscribe(&text, |view, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(prompt) = view.draft.prompts.active_mut()
            {
                prompt.text = input.read(cx).value().to_string();
                cx.notify();
            }
        }));
        Self {
            show_prompts: false,
            show_base_prompt: false,
            name,
            text,
        }
    }
}

#[derive(Clone, Hash)]
struct Choice(usize, SharedString);

impl SearchableListItem for Choice {
    type Value = usize;
    fn title(&self) -> SharedString {
        self.1.clone()
    }
    fn value(&self) -> &usize {
        &self.0
    }
}

fn available_name(library: &AssessmentPrompts, base: &str) -> String {
    let base = base.trim();
    let mut name = base.to_owned();
    let mut next = 2;
    while library
        .entries
        .iter()
        .any(|entry| entry.name.trim().to_lowercase() == name.to_lowercase())
    {
        let suffix = format!(" {next}");
        name = base
            .chars()
            .take(AssessmentPrompts::MAX_NAME_CHARS - suffix.len())
            .collect();
        name.push_str(&suffix);
        next += 1;
    }
    name
}

impl SettingsDialogView {
    pub(super) fn sync_prompt_inputs(&self, window: &mut Window, cx: &mut Context<Self>) {
        let entry = self.draft.prompts.active();
        self.prompt_inputs.name.update(cx, |input, cx| {
            input.set_value(entry.map_or("", |p| &p.name).to_owned(), window, cx);
        });
        self.prompt_inputs.text.update(cx, |input, cx| {
            input.set_value(entry.map_or("", |p| &p.text).to_owned(), window, cx);
        });
    }

    fn add_prompt(&mut self, duplicate: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(library) = self.draft.prompts.current.as_mut() else {
            return;
        };
        let prompt = if duplicate && let Some(active) = library.active() {
            AssessmentPrompt {
                id: Uuid::new_v4(),
                name: available_name(library, &active.name),
                text: active.text.clone(),
            }
        } else {
            AssessmentPrompt {
                id: Uuid::new_v4(),
                name: String::new(),
                text: String::new(),
            }
        };
        library.selected = library.entries.len();
        library.entries.push(prompt);
        self.sync_prompt_inputs(window, cx);
        self.prompt_inputs
            .name
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn delete_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.draft.prompts.active() else {
            return;
        };
        let locale = current_locale(cx);
        let question = I18n::t(locale, "settings", "promptDeleteTitle");
        let answer = window.prompt(
            PromptLevel::Warning,
            question,
            Some(&entry.name),
            &[
                PromptButton::cancel(I18n::t(locale, "profile", "cancel")),
                PromptButton::new(I18n::t(locale, "profile", "delete")),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if matches!(answer.await, Ok(1)) {
                let _ = this.update_in(cx, |view, window, cx| {
                    let Some(library) = view.draft.prompts.current.as_mut() else {
                        return;
                    };
                    library.entries.remove(library.selected);
                    library.selected = library
                        .selected
                        .min(library.entries.len().saturating_sub(1));
                    view.sync_prompt_inputs(window, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn restore_examples(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let library = self
            .draft
            .prompts
            .current
            .get_or_insert_with(AssessmentPrompts::default);
        for mut example in AssessmentPrompts::default().entries {
            if !library.entries.iter().any(|item| item.text == example.text) {
                if library.entries.iter().any(|entry| entry.id == example.id) {
                    example.id = Uuid::new_v4();
                }
                example.name = available_name(library, &example.name);
                library.entries.push(example);
            }
        }
        self.sync_prompt_inputs(window, cx);
        cx.notify();
    }

    pub(super) fn save_prompts(
        &mut self,
        after: Option<GuardedDestination>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(prompts) = self.draft.prompts.current.clone() else {
            return;
        };
        let path = self
            .provider
            .credentials_path
            .as_deref()
            .map(super::provider::prompts_path);
        self.saving = true;
        self.busy.set_busy_cx(true, cx);
        self.save_error = None;
        self.conflict = false;
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            let path = path?;
            write_local_file(&path, &prompts).ok()?;
            Some(prompts)
        });
        cx.spawn_in(window, async move |this, cx| {
            let saved = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.saving = false;
                view.busy.set_busy_cx(false, cx);
                if let Some(prompts) = saved {
                    view.draft.prompts.saved = Some(prompts.clone());
                    if let Some(facade) = &view.facade {
                        facade.state().set_assessment_prompts(Some(prompts));
                    }
                    view.apply_remaining(after, window, cx);
                } else {
                    view.save_error =
                        Some(I18n::t(current_locale(cx), "settings", "promptSaveError").into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn provider_section(
        &self,
        disabled: bool,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = current_locale(cx);
        let tabs = vec![
            TextNavItem::new(
                "connection",
                I18n::t(locale, "settings", "providerConnection"),
            )
            .element_id("provider-connection-tab")
            .disabled(disabled),
            TextNavItem::new("prompts", I18n::t(locale, "settings", "promptTab"))
                .element_id("provider-prompts-tab")
                .disabled(disabled),
        ];
        let entity = cx.entity();
        let show = self.prompt_inputs.show_prompts;
        div()
            .v_flex()
            .gap(px(12.0))
            .child(
                TextNavBar::new("provider-tabs", tabs)
                    .active(Some(if show { "prompts" } else { "connection" }))
                    .density(TextNavDensity::Inline)
                    .palette(p)
                    .on_select(move |id, _, cx| {
                        entity.update(cx, |view, cx| {
                            view.prompt_inputs.show_prompts = id == "prompts";
                            cx.notify();
                        });
                    }),
            )
            .child(if show {
                self.prompt_section(disabled || self.facade.is_none(), p, window, cx)
                    .into_any_element()
            } else {
                self.connection_section(disabled, p, cx).into_any_element()
            })
    }

    fn prompt_section(
        &self,
        disabled: bool,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = current_locale(cx);
        let t = |key| I18n::t(locale, "settings", key);
        let draft = &self.draft.prompts;
        let library = draft.current.as_ref();
        let valid = draft.valid();
        let saved = draft.saved.as_ref().and_then(AssessmentPrompts::active);
        let status = match saved {
            Some(prompt) => I18n::format(
                locale,
                "settings",
                "promptActive",
                &[("name", Param::from(prompt.name.as_str()))],
            ),
            None if draft.saved.is_none() => t("promptReadError").to_owned(),
            None => t("promptEmpty").to_owned(),
        };
        let choices = library
            .into_iter()
            .flat_map(|l| &l.entries)
            .enumerate()
            .map(|(i, entry)| {
                Choice(
                    i,
                    if entry.name.trim().is_empty() {
                        t("promptUntitled").into()
                    } else {
                        entry.name.clone().into()
                    },
                )
            })
            .collect();
        let picker = searchable_select(
            "assessment-prompt-picker",
            choices,
            library.filter(|l| l.active().is_some()).map(|l| l.selected),
            |view: &mut Self, index, window, cx| {
                if let Some(library) = &mut view.draft.prompts.current
                    && index < library.entries.len()
                {
                    library.selected = index;
                    view.sync_prompt_inputs(window, cx);
                }
            },
            window,
            cx,
        )
        .accessibility_label(t("promptLibrary"))
        .search_placeholder(t("promptLibrary"))
        .disabled(disabled || !valid || draft.active().is_none());
        div()
            .v_flex()
            .gap(px(8.0))
            .child(
                div()
                    .text_panel()
                    .text_color(if draft.saved.is_none() {
                        p.danger_text
                    } else {
                        p.text
                    })
                    .child(status),
            )
            .child(
                div()
                    .text_label()
                    .text_color(p.muted)
                    .child(t("promptLibrary")),
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().flex_1().min_w(px(0.)).child(picker))
                    .child(
                        ActionButton::new("assessment-prompt-new")
                            .icon(ActionIconName::Add)
                            .label(t("promptNew"))
                            .palette(p)
                            .disabled(disabled || !valid || library.is_none())
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.add_prompt(false, window, cx)
                            })),
                    )
                    .child(
                        ActionButton::new("assessment-prompt-copy")
                            .icon(ActionIconName::Copy)
                            .label(t("promptDuplicate"))
                            .palette(p)
                            .disabled(disabled || !valid || draft.active().is_none())
                            .on_click(
                                cx.listener(|view, _, window, cx| {
                                    view.add_prompt(true, window, cx)
                                }),
                            ),
                    )
                    .child(
                        ActionButton::new("assessment-prompt-delete")
                            .icon(ActionIconName::Delete)
                            .label(t("promptDelete"))
                            .palette(p)
                            .danger()
                            .disabled(disabled || draft.active().is_none())
                            .on_click(
                                cx.listener(|view, _, window, cx| view.delete_prompt(window, cx)),
                            ),
                    ),
            )
            .when_some(draft.active(), |panel, entry| {
                panel
                    .child(
                        div()
                            .text_label()
                            .text_color(p.muted)
                            .child(t("promptName")),
                    )
                    .child(
                        Input::new(&self.prompt_inputs.name)
                            .id("assessment-prompt-name")
                            .aria_label(t("promptName"))
                            .disabled(disabled),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_label().text_color(p.muted).child(t("promptTab")))
                            .child(div().text_micro().text_color(p.muted).child(format!(
                                "{} / {}",
                                format_uint(locale, entry.text.chars().count() as u64),
                                format_uint(locale, AssessmentPrompts::MAX_TEXT_CHARS as u64)
                            ))),
                    )
                    .child(
                        div().id("assessment-prompt-editor").test_support().child(
                            Textarea::new(&self.prompt_inputs.text)
                                .accessibility_id("assessment-prompt-text")
                                .aria_label(t("promptTab"))
                                .disabled(disabled),
                        ),
                    )
            })
            .when(!valid, |panel| {
                panel.child(
                    div()
                        .text_meta()
                        .text_color(p.danger_text)
                        .child(t("promptInvalid")),
                )
            })
            .when(
                valid && draft.active().is_none() && library.is_some() && saved.is_some(),
                |panel| {
                    panel.child(
                        div()
                            .text_meta()
                            .text_color(p.muted)
                            .child(t("promptEmpty")),
                    )
                },
            )
            .child(div().text_meta().text_color(p.muted).child(t("promptHint")))
            .child(
                div()
                    .v_flex()
                    .gap(px(6.0))
                    .p(px(10.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface_alt)
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_label()
                                    .text_color(p.text)
                                    .child(t("promptBaseHeading")),
                            )
                            .child(
                                ActionButton::new("assessment-base-prompt-toggle")
                                    .label(if self.prompt_inputs.show_base_prompt {
                                        t("promptBaseToggleHide")
                                    } else {
                                        t("promptBaseToggleShow")
                                    })
                                    .palette(p)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.prompt_inputs.show_base_prompt =
                                            !view.prompt_inputs.show_base_prompt;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_meta()
                            .text_color(p.muted)
                            .child(t("promptBaseHint")),
                    )
                    .when(self.prompt_inputs.show_base_prompt, |box_el| {
                        box_el.child(
                            div()
                                .id("assessment-base-prompt-preview")
                                .p(px(8.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(p.border)
                                .bg(p.surface)
                                .text_micro()
                                .text_color(p.muted)
                                .child(BASE_SYSTEM_PROMPT.trim()),
                        )
                    }),
            )
            .child(
                div().h_flex().child(
                    ActionButton::new("assessment-prompt-restore")
                        .icon(ActionIconName::Reset)
                        .label(t("promptRestore"))
                        .palette(p)
                        .disabled(disabled || !valid)
                        .on_click(
                            cx.listener(|view, _, window, cx| view.restore_examples(window, cx)),
                        ),
                ),
            )
    }
}
