//! Local credential settings for AI match assessments.
use super::SettingsDialogView;
use crate::{
    i18n::current_locale,
    theme::{NeonPalette, NeonTypographyExt},
    ui::action_button::ActionButton,
};
use gpui_kit::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Styled, Task, Window,
    base::StyledExt,
    component::input::{Input, InputState},
    div, px,
};
use neondojo::{
    facade::BackendFacade,
    match_assessment::{AssessmentProvider, DEFAULT_MODEL, OPENAI_BASE_URL},
};
use neondojo_i18n::I18n;

pub(crate) const KEYCHAIN_SERVICE: &str = "NeonDojo AI match assessment";

#[derive(serde::Serialize, serde::Deserialize)]
struct ProviderAccount {
    base_url: String,
    model: String,
}

pub(crate) fn decode_credentials(
    item: Option<(String, Vec<u8>)>,
) -> anyhow::Result<Option<AssessmentProvider>> {
    let Some((account, password)) = item else {
        return Ok(None);
    };
    let account: ProviderAccount = serde_json::from_str(&account)?;
    String::from_utf8(password)
        .ok()
        .and_then(|key| AssessmentProvider::from_settings(&account.base_url, &account.model, key))
        .map(Some)
        .ok_or_else(|| anyhow::anyhow!("Invalid assessment credential"))
}

/// Retain a saved secret only for its original provider, including the base path.
fn retained_key(item: Option<(String, Vec<u8>)>, base_url: &str) -> Result<String, &'static str> {
    let (account, password) = item.ok_or("providerInvalid")?;
    let saved: ProviderAccount =
        serde_json::from_str(&account).map_err(|_| "providerKeychainError")?;
    if saved.base_url != base_url.trim().trim_end_matches('/') {
        return Err("providerNeedsKey");
    }
    String::from_utf8(password).map_err(|_| "providerKeychainError")
}

fn save_provider(
    base_url: String,
    model: String,
    entered_key: String,
    cx: &App,
) -> Task<Result<Option<AssessmentProvider>, &'static str>> {
    let saved = entered_key
        .is_empty()
        .then(|| cx.read_credentials(KEYCHAIN_SERVICE));
    cx.spawn(async move |cx| {
        let key = match saved {
            Some(read) => {
                retained_key(read.await.map_err(|_| "providerKeychainError")?, &base_url)?
            }
            None => entered_key,
        };
        let provider = AssessmentProvider::from_settings(&base_url, &model, key.clone())
            .ok_or("providerInvalid")?;
        let account = ProviderAccount {
            base_url: provider.base_url().into(),
            model: provider.model().into(),
        };
        let metadata = serde_json::to_string(&account).expect("serialize provider account strings");
        cx.update(|cx| cx.write_credentials(KEYCHAIN_SERVICE, &metadata, key.as_bytes()))
            .await
            .map_err(|_| "providerKeychainError")?;
        Ok(Some(provider))
    })
}

pub(super) struct ProviderInputs {
    endpoint: Entity<InputState>,
    model: Entity<InputState>,
    secret: Entity<InputState>,
    pub(super) busy: bool,
    message: Option<&'static str>,
}

impl ProviderInputs {
    pub(super) fn new(
        facade: Option<&BackendFacade>,
        window: &mut Window,
        cx: &mut Context<SettingsDialogView>,
    ) -> Self {
        let provider = facade.and_then(|f| f.state().desktop_assessment_provider());
        Self {
            endpoint: cx.new(|cx| {
                InputState::new(window, cx).default_value(
                    provider
                        .as_ref()
                        .map_or(OPENAI_BASE_URL, |p| p.base_url())
                        .to_owned(),
                )
            }),
            model: cx.new(|cx| {
                InputState::new(window, cx).default_value(facade.map_or_else(
                    || DEFAULT_MODEL.to_owned(),
                    |f| f.state().assessment_model(),
                ))
            }),
            secret: cx.new(|cx| InputState::new(window, cx).masked(true)),
            busy: false,
            message: None,
        }
    }
}

impl SettingsDialogView {
    pub(super) fn provider_section(
        &self,
        disabled: bool,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = current_locale(cx);
        let t = |key| I18n::t(locale, "settings", key);
        let saved = self
            .facade
            .as_ref()
            .and_then(|f| f.state().desktop_assessment_provider());
        let status = self.provider.message.unwrap_or(match saved.as_deref() {
            Some(provider) if provider.configured() => "providerSaved",
            Some(_) => "providerKeychainError",
            None => "providerDefault",
        });
        let field = |label, input, id: &'static str| {
            div()
                .v_flex()
                .gap(px(3.0))
                .child(div().text_meta().child(t(label)))
                .child(
                    Input::new(input)
                        .id(id)
                        .aria_label(t(label))
                        .disabled(disabled),
                )
        };
        div()
            .v_flex()
            .gap(px(8.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface_alt)
            .child(div().text_panel().child(t("providerHeading")))
            .child(field(
                "providerUrl",
                &self.provider.endpoint,
                "assessment-provider-url",
            ))
            .child(field(
                "providerModel",
                &self.provider.model,
                "assessment-provider-model",
            ))
            .child(field(
                if saved.as_ref().is_some_and(|p| p.configured()) {
                    "providerKeepKey"
                } else {
                    "providerKey"
                },
                &self.provider.secret,
                "assessment-provider-key",
            ))
            .child(
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("save-assessment-provider")
                            .label(t("providerSave"))
                            .palette(p)
                            .disabled(disabled || self.facade.is_none())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.change_provider(false, window, cx)
                            })),
                    )
                    .child(
                        ActionButton::new("remove-assessment-provider")
                            .label(t("providerRemove"))
                            .palette(p)
                            .disabled(disabled || saved.is_none())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.change_provider(true, window, cx)
                            })),
                    ),
            )
            .child(div().text_meta().child(t(status)))
    }

    fn change_provider(&mut self, remove: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        if self.provider.busy {
            return;
        }
        let task = if remove {
            let delete = cx.delete_credentials(KEYCHAIN_SERVICE);
            cx.background_executor().spawn(async move {
                delete
                    .await
                    .map(|()| None)
                    .map_err(|_| "providerKeychainError")
            })
        } else {
            save_provider(
                self.provider.endpoint.read(cx).value().into(),
                self.provider.model.read(cx).value().into(),
                self.provider.secret.read(cx).value().into(),
                cx,
            )
        };
        self.provider
            .secret
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.provider.busy = true;
        self.busy.set_busy_cx(true, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let success = result.is_ok();
            let status = match result {
                Ok(provider) => {
                    facade.state().set_desktop_assessment_provider(provider);
                    if remove {
                        "providerDefault"
                    } else {
                        "providerSaved"
                    }
                }
                Err(message) => message,
            };
            let _ = this.update_in(cx, |view, window, cx| {
                view.provider.busy = false;
                view.busy.set_busy_cx(false, cx);
                view.provider.message = Some(status);
                if success {
                    let provider = facade.state().desktop_assessment_provider();
                    let base = provider
                        .as_ref()
                        .map_or(OPENAI_BASE_URL, |p| p.base_url())
                        .to_owned();
                    view.provider
                        .endpoint
                        .update(cx, |input, cx| input.set_value(base, window, cx));
                    view.provider.model.update(cx, |input, cx| {
                        input.set_value(facade.state().assessment_model(), window, cx)
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_changes_keep_the_key_only_on_the_saved_base_url() {
        let saved = Some((
            r#"{"base_url":"https://example.org/team/v1","model":"old-model"}"#.into(),
            b"test.value".to_vec(),
        ));
        let base = "https://example.org/team/v1/";
        let key = retained_key(saved.clone(), base).unwrap();
        let provider = AssessmentProvider::from_settings(base, "new-model", key).unwrap();
        assert_eq!(provider.model(), "new-model");
        assert!(retained_key(saved.clone(), "https://other.example/v1").is_err());
        assert!(retained_key(saved, "https://example.org/other/v1").is_err());
    }

    #[test]
    fn keychain_item_restores_its_model_and_destination_together() {
        let account = r#"{"base_url":"https://example.org/v1","model":"other-model"}"#;
        assert!(decode_credentials(None).unwrap().is_none());
        let provider = decode_credentials(Some((account.into(), b"test.value".to_vec())))
            .unwrap()
            .unwrap();
        assert!(provider.configured());
        assert_eq!(provider.base_url(), "https://example.org/v1");
        assert_eq!(provider.model(), "other-model");
        assert!(decode_credentials(Some((account.into(), vec![0xff]))).is_err());
        assert!(decode_credentials(Some(("{}".into(), b"test".to_vec()))).is_err());
    }
}
