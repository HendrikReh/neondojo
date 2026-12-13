//! Local window size controls for Settings → Appearance.
use super::SettingsDialogView;
use crate::{
    i18n::current_locale,
    local_state::LocalUiState,
    theme::{NeonTheme, NeonTypographyExt},
    ui::{
        action_button::ActionButton, icons::ActionIconName, searchable_select::searchable_select,
    },
    window_size::{Preset, WindowSizePref, available, current, dimensions, minimum_frame},
};
use gpui_kit::{
    AppContext, BorrowAppContext, Context, Entity, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, SharedString, Styled, Subscription, TestSupportExt, Window,
    base::StyledExt,
    component::{
        Disableable,
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
        searchable_list::SearchableListItem,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo_i18n::{I18n, Locale, Param};

#[derive(Debug, Clone)]
pub(super) struct WindowDraft {
    saved: WindowSizePref,
    preset: Preset,
    values: [String; 2],
    unlimited: [bool; 2],
}

impl Default for WindowDraft {
    fn default() -> Self {
        Self::new(WindowSizePref::default())
    }
}

impl WindowDraft {
    pub(super) fn new(saved: WindowSizePref) -> Self {
        let limits = saved.limits();
        Self {
            saved,
            preset: saved.preset,
            values: limits.map(|v| v.map(|n| n.to_string()).unwrap_or_default()),
            unlimited: limits.map(|v| v.is_none()),
        }
    }

    fn select(&mut self, preset: Preset, actual: [u32; 2]) {
        if preset == self.preset {
            return;
        }
        let limits = if preset == Preset::Custom {
            self.saved
                .custom
                .unwrap_or_else(|| self.preset.dimensions().unwrap_or(actual).map(Some))
        } else {
            preset
                .dimensions()
                .map(|pair| pair.map(Some))
                .unwrap_or_default()
        };
        self.preset = preset;
        self.unlimited = limits.map(|v| v.is_none());
        self.values = limits.map(|v| v.map(|n| n.to_string()).unwrap_or_default());
    }

    fn use_current(&mut self, actual: [u32; 2]) {
        self.preset = Preset::Custom;
        self.values = actual.map(|n| n.to_string());
        self.unlimited = [false; 2];
    }

    fn toggle(&mut self, axis: usize, unlimited: bool, actual: [u32; 2]) {
        self.preset = Preset::Custom;
        self.unlimited[axis] = unlimited;
        if !unlimited && self.values[axis].is_empty() {
            self.values[axis] = actual[axis].to_string();
        }
    }

    fn step(&mut self, axis: usize, delta: i32) {
        if !self.unlimited[axis]
            && let Ok(value) = self.values[axis].parse::<u32>()
        {
            self.values[axis] = value.saturating_add_signed(delta).to_string();
            self.preset = Preset::Custom;
        }
    }

    pub(super) fn parsed(&self) -> Option<WindowSizePref> {
        let mut next = WindowSizePref {
            preset: self.preset,
            ..self.saved
        };
        if self.preset == Preset::Custom {
            let mut limits = [None; 2];
            let minimum = dimensions(minimum_frame());
            for (i, value) in self.values.iter().enumerate() {
                if !self.unlimited[i] {
                    let n = value.parse::<u32>().ok()?;
                    if n < minimum[i] || !value.bytes().all(|c| c.is_ascii_digit()) {
                        return None;
                    }
                    limits[i] = Some(n);
                }
            }
            next.custom = Some(limits);
        }
        Some(next)
    }

    pub(super) fn dirty(&self) -> bool {
        self.parsed() != Some(self.saved)
    }

    pub(super) fn discard(&mut self) {
        *self = Self::new(self.saved);
    }
}

#[derive(Clone, Hash)]
struct Choice(Preset, SharedString);

impl SearchableListItem for Choice {
    type Value = Preset;
    fn title(&self) -> SharedString {
        self.1.clone()
    }
    fn value(&self) -> &Preset {
        &self.0
    }
}

fn pair([width, height]: [u32; 2]) -> String {
    format!("{width} × {height} pt")
}

fn choice(preset: Preset, locale: Locale) -> Choice {
    let key = match preset {
        Preset::Unlimited => "unlimited",
        Preset::Laptop14 => "laptop14",
        Preset::Laptop16 => "laptop16",
        Preset::Desktop24 => "desktop24",
        Preset::Desktop27 => "desktop27",
        Preset::Desktop32 => "desktop32",
        Preset::Ultrawide => "ultrawide",
        Preset::Custom => "custom",
    };
    let label = I18n::t(locale, "window-size", key);
    Choice(
        preset,
        match preset.dimensions() {
            Some(s) => format!("{label} · {}", pair(s)).into(),
            None => label.into(),
        },
    )
}

impl SettingsDialogView {
    pub(super) fn window_inputs(
        draft: &WindowDraft,
        subscriptions: &mut Vec<Subscription>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Entity<InputState>; 2] {
        std::array::from_fn(|axis| {
            let input =
                cx.new(|cx| InputState::new(window, cx).default_value(draft.values[axis].clone()));
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |view, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input.read(cx).value().to_string();
                        let draft = &mut view.draft.window_size;
                        if draft.values[axis] != value && !draft.unlimited[axis] {
                            draft.values[axis] = value;
                            draft.preset = Preset::Custom;
                            cx.notify();
                        }
                    }
                },
            ));
            input
        })
    }

    pub(super) fn sync_window_inputs(&self, window: &mut Window, cx: &mut Context<Self>) {
        for (input, value) in self
            .window_inputs
            .iter()
            .zip(&self.draft.window_size.values)
        {
            if input.read(cx).value().as_ref() != value {
                input.update(cx, |input, cx| input.set_value(value.clone(), window, cx));
            }
        }
        cx.notify();
    }

    pub(super) fn commit_window_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = &mut self.draft.window_size;
        if !draft.dirty() {
            return;
        }
        let Some(next) = draft.parsed() else { return };
        cx.update_global::<LocalUiState, _>(|state, _| {
            state.window_size = next;
            if let Some(path) = &self.persist_path {
                state.save_debounced(path);
            }
        });
        draft.saved = next;
        crate::window_size::apply(window, cx);
    }

    pub(super) fn window_section(
        &self,
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let text = move |key| I18n::t(locale, "window-size", key);
        let draft = &self.draft.window_size;
        let actual = dimensions(current(window).size);
        let usable = available(window, cx).size;
        let parsed = draft.parsed();
        let effective = parsed
            .map(|pref| pair(dimensions(pref.effective(usable))))
            .unwrap_or_else(|| "—".into());

        let select = searchable_select(
            "window-size-preset",
            Preset::ALL.into_iter().map(|v| choice(v, locale)).collect(),
            Some(draft.preset),
            |view: &mut Self, preset, window, cx| {
                view.draft
                    .window_size
                    .select(preset, dimensions(current(window).size));
                view.sync_window_inputs(window, cx);
            },
            window,
            cx,
        )
        .accessibility_label(text("preset"))
        .search_placeholder(text("preset"))
        .disabled(disabled);

        let axes = ["width", "height"]
            .into_iter()
            .enumerate()
            .map(|(axis, key)| {
                let input_id = ["window-max-width", "window-max-height"][axis];
                let unlimited_id = ["window-unlimited-width", "window-unlimited-height"][axis];
                let label = text(key);
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().w(px(156.)).text_label().child(label))
                    .child(
                        div()
                            .w(px(120.))
                            .tabular_nums()
                            .capture_key_down(cx.listener(
                                move |view, event: &KeyDownEvent, window, cx| {
                                    if disabled {
                                        return;
                                    }
                                    let direction = match event.keystroke.key.as_str() {
                                        "up" => 1,
                                        "down" => -1,
                                        _ => return,
                                    };
                                    cx.stop_propagation();
                                    let step = if event.keystroke.modifiers.shift {
                                        10
                                    } else {
                                        1
                                    };
                                    view.draft.window_size.step(axis, direction * step);
                                    view.sync_window_inputs(window, cx);
                                },
                            ))
                            .child(
                                Input::new(&self.window_inputs[axis])
                                    .id(input_id)
                                    .aria_label(label)
                                    .disabled(disabled || draft.unlimited[axis]),
                            ),
                    )
                    .child(div().text_meta().text_color(p.muted).child("pt"))
                    .child(
                        Checkbox::new(unlimited_id)
                            .label(text("unlimited"))
                            .accessibility_label(format!("{} · {}", label, text("unlimited")))
                            .checked(draft.unlimited[axis])
                            .disabled(disabled)
                            .on_change(cx.listener(move |view, &checked, window, cx| {
                                view.draft.window_size.toggle(
                                    axis,
                                    checked,
                                    dimensions(current(window).size),
                                );
                                view.sync_window_inputs(window, cx);
                            })),
                    )
            })
            .collect::<Vec<_>>();

        div()
            .id("settings-window-size")
            .test_support()
            .v_flex()
            .flex_none()
            .gap(px(9.))
            .border_t_1()
            .border_color(p.border)
            .pt(px(12.))
            .text_color(p.text)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(12.))
                    .child(div().text_panel().child(text("title")))
                    .child(div().text_meta().text_color(p.muted).child(text("local"))),
            )
            .child(div().text_meta().text_color(p.muted).child(text("help")))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().w(px(156.)).text_label().child(text("preset")))
                    .child(div().w(px(355.)).child(select)),
            )
            .children(axes)
            .when(parsed.is_none(), |this| {
                this.child(
                    div()
                        .text_meta()
                        .text_color(p.danger_text)
                        .child(I18n::format(
                            locale,
                            "window-size",
                            "invalid",
                            &[("minimum", Param::from(pair(dimensions(minimum_frame()))))],
                        )),
                )
            })
            .child(
                div()
                    .h_flex()
                    .gap(px(10.))
                    .child(
                        ActionButton::new("window-use-current")
                            .icon(ActionIconName::Expand)
                            .label(text("useCurrent"))
                            .palette(p)
                            .disabled(disabled)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.draft
                                    .window_size
                                    .use_current(dimensions(current(window).size));
                                view.sync_window_inputs(window, cx);
                            })),
                    )
                    .child(
                        ActionButton::new("window-size-reset")
                            .icon(ActionIconName::Reset)
                            .label(text("reset"))
                            .palette(p)
                            .disabled(disabled)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.draft
                                    .window_size
                                    .select(Preset::Unlimited, dimensions(current(window).size));
                                view.sync_window_inputs(window, cx);
                            })),
                    ),
            )
            .child(
                div().h_flex().gap(px(12.)).children(
                    [
                        ("current", pair(actual)),
                        ("available", pair(dimensions(usable))),
                        ("effective", effective),
                    ]
                    .into_iter()
                    .map(|(key, value)| {
                        div()
                            .v_flex()
                            .flex_1()
                            .gap(px(3.))
                            .child(div().text_meta().text_color(p.muted).child(text(key)))
                            .child(div().text_label().tabular_nums().child(value))
                    }),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_custom_uses_current_or_preset_then_recalls_last_applied_custom() {
        let actual = [1470, 908];
        let mut draft = WindowDraft::default();
        draft.select(Preset::Custom, actual);
        assert_eq!(draft.parsed().unwrap().limits(), actual.map(Some));
        draft.select(Preset::Desktop27, actual);
        draft.select(Preset::Custom, actual);
        assert_eq!(draft.parsed().unwrap().limits(), [Some(1920), Some(1080)]);
        draft.toggle(1, true, actual);
        draft.step(0, -10);
        let custom = draft.parsed().unwrap();
        assert_eq!(custom.limits(), [Some(1910), None]);
        let mut draft = WindowDraft::new(custom);
        draft.select(Preset::Laptop14, actual);
        let mut reopened = WindowDraft::new(draft.parsed().unwrap());
        reopened.select(Preset::Custom, actual);
        assert_eq!(reopened.parsed(), Some(custom));
        reopened.select(Preset::Unlimited, actual);
        let reset = reopened.parsed().unwrap();
        assert_eq!(reset.limits(), [None, None]);
        assert_eq!(reset.custom, custom.custom);
    }

    #[test]
    fn invalid_drafts_stay_dirty_and_discard_does_not_change_custom() {
        let saved = WindowSizePref {
            preset: Preset::Desktop24,
            custom: Some([None, Some(900)]),
        };
        let mut draft = WindowDraft::new(saved);
        let minimum = dimensions(minimum_frame());
        draft.use_current(minimum);
        assert!(draft.parsed().is_some());
        for axis in 0..2 {
            draft.use_current(minimum);
            draft.step(axis, -1);
            assert!(draft.parsed().is_none());
            draft.step(axis, 1);
            assert!(draft.parsed().is_some());
            for invalid in ["", "-5", "1520.5", "1520,5", "10pt", "999999999999"] {
                draft.values[axis] = invalid.into();
                assert!(draft.dirty());
                assert!(draft.parsed().is_none());
            }
        }
        draft.discard();
        assert!(!draft.dirty());
        assert_eq!(draft.parsed(), Some(saved));
    }
}
