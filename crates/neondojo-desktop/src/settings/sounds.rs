//! Settings → Sounds. Previews are independent of the profile’s mute switch.
use super::SettingsDialogView;
use crate::i18n::current_locale;
use crate::local_state::LocalUiState;
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::ui::{action_button::ActionButton, icons::ActionIconName};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, TestSupportExt,
    base::StyledExt,
    component::{Disableable, radio::Radio, switch::Switch},
    div, px,
};
use neondojo_board::{PlayAudioEngine, audio::SoundPair};
use neondojo_i18n::I18n;

impl SettingsDialogView {
    pub(super) fn stop_sound_preview(&mut self) {
        if let Some(engine) = self.sound_preview.take() {
            engine.stop();
        }
    }

    fn preview_pair(&mut self, pair: &'static SoundPair) {
        let engine = self.sound_preview.get_or_insert_with(|| {
            if cfg!(test) {
                PlayAudioEngine::silent(true)
            } else {
                PlayAudioEngine::new(true)
            }
        });
        engine.preview(pair);
    }

    fn select_pair(&mut self, pair: &'static SoundPair, cx: &mut Context<Self>) {
        self.draft.pending_sound_pair =
            (pair.id != LocalUiState::sound_pair(cx).id).then_some(pair.id);
        cx.notify();
    }

    pub(super) fn render_sounds(
        &self,
        disabled: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let selected = self
            .draft
            .pending_sound_pair
            .unwrap_or_else(|| LocalUiState::sound_pair(cx).id);
        let rows = SoundPair::ALL.iter().enumerate().map(|(index, pair)| {
            let active = selected == pair.id;
            let title = I18n::t(locale, "sound-pair", pair.id);
            let label = if index == 0 {
                title.to_owned()
            } else {
                format!("{index:02}  {title}")
            };
            let description = I18n::t(locale, "sound-character", pair.id);
            div()
                .h_flex()
                .items_center()
                .flex_none()
                .gap(px(12.0))
                .px(px(12.0))
                .py(px(4.0))
                .bg(if active { p.selected } else { p.surface })
                .border_b_1()
                .border_color(p.border)
                .child(
                    Radio::new(SharedString::from(format!("sound-select-{}", pair.id)))
                        .w(px(161.0))
                        .disabled(disabled)
                        .flex_none()
                        .py(px(4.0))
                        .label(label)
                        .checked(active)
                        .on_change(cx.listener(move |this, checked, _, cx| {
                            if *checked {
                                this.select_pair(pair, cx);
                            }
                        })),
                )
                .child(
                    div()
                        .flex_1()
                        .text_body()
                        .text_color(p.muted)
                        .child(description),
                )
                .child(
                    ActionButton::new(SharedString::from(format!("sound-preview-{}", pair.id)))
                        .icon(ActionIconName::Play)
                        .disabled(disabled)
                        .label(I18n::t(locale, "sound-pair", "preview"))
                        .tooltip(I18n::format(
                            locale,
                            "sound-pair",
                            "listen",
                            &[("name", title.into())],
                        ))
                        .on_click(cx.listener(move |this, _, _, _| this.preview_pair(pair))),
                )
        });
        div()
            .id("settings-section-sounds")
            .test_support()
            .v_flex()
            .flex_none()
            .w_full()
            .max_w(px(780.0))
            .gap(px(8.0))
            .child(
                Switch::new("settings-play-sounds")
                    .flex_none()
                    .label(I18n::t(locale, "profile", "play_sounds"))
                    .checked(self.draft.draft_config.general.play_sounds)
                    .disabled(disabled)
                    .on_change(cx.listener(|view, &checked, _, cx| {
                        view.draft.draft_config.general.play_sounds = checked;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .pt(px(6.0))
                    .text_panel()
                    .child(I18n::t(locale, "sound-pair", "title")),
            )
            .child(div().text_body().text_color(p.muted).child(I18n::t(
                locale,
                "sound-pair",
                "help",
            )))
            .child(
                div()
                    .id("sound-pairs")
                    .test_support()
                    .v_flex()
                    .flex_none()
                    .border_1()
                    .border_color(p.border)
                    .rounded(px(8.0))
                    .overflow_hidden()
                    .children(rows),
            )
    }
}
