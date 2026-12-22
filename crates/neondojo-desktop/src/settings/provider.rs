//! Local credential settings for AI match assessments.
use super::SettingsDialogView;
use crate::{
    i18n::current_locale,
    theme::{NeonPalette, NeonTypographyExt},
    ui::action_button::ActionButton,
};
use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Styled, Window,
    base::StyledExt,
    component::{
        input::{Input, InputState},
        radio::RadioGroup,
    },
    div, px,
};
use neondojo::{
    facade::BackendFacade,
    match_assessment::{
        ANTHROPIC_BASE_URL, AssessmentPrompts, AssessmentProvider, DEFAULT_ANTHROPIC_MODEL,
        DEFAULT_ANTHROPIC_REASONING_EFFORT, DEFAULT_MODEL, DEFAULT_OPENAI_MODEL,
        DEFAULT_REASONING_EFFORT, OMLX_BASE_URL, OPENAI_BASE_URL, ReasoningEffort, is_loopback_url,
    },
};
use neondojo_i18n::I18n;

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

#[derive(serde::Serialize, serde::Deserialize)]
struct ProviderCredentials {
    base_url: String,
    model: String,
    /// Files saved before the effort was configurable use the default.
    #[serde(default)]
    reasoning_effort: ReasoningEffort,
    key: String,
}

pub(crate) fn prompts_path(credentials: &Path) -> PathBuf {
    credentials.with_file_name("assessment-prompts.json")
}

pub(crate) fn credentials_path() -> Option<PathBuf> {
    dirs::data_local_dir()
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join("NeonDojo/assessment-provider.json"))
}

fn read_local_file<T: serde::de::DeserializeOwned>(path: &Path) -> anyhow::Result<Option<T>> {
    let open = fs::symlink_metadata(path).and_then(|metadata| {
        if !metadata.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "assessment settings must be a regular file",
            ));
        }
        File::open(path)
    });
    let file = match open {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    Ok(Some(serde_json::from_reader(io::BufReader::new(file))?))
}

fn read_saved_credentials(path: &Path) -> anyhow::Result<Option<ProviderCredentials>> {
    read_local_file(path)
}

pub(crate) fn load_prompts(path: &Path) -> anyhow::Result<AssessmentPrompts> {
    let prompts = read_local_file::<AssessmentPrompts>(path)?.unwrap_or_default();
    anyhow::ensure!(prompts.valid(), "Invalid assessment prompt library");
    Ok(prompts)
}

pub(crate) fn load_credentials(path: &Path) -> anyhow::Result<Option<AssessmentProvider>> {
    read_saved_credentials(path)?
        .map(|saved| {
            AssessmentProvider::from_settings(
                &saved.base_url,
                &saved.model,
                saved.reasoning_effort,
                saved.key,
            )
            .ok_or_else(|| anyhow::anyhow!("Invalid saved assessment provider"))
        })
        .transpose()
}

pub(super) fn write_local_file(
    path: &Path,
    settings: &impl serde::Serialize,
) -> anyhow::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Missing settings directory"))?;
    fs::create_dir_all(directory)?;
    // The sibling temporary file is owner-only from creation and is cleaned up on error.
    let mut temp = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(temp.as_file_mut(), settings)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

fn save_provider(
    path: &Path,
    base_url: &str,
    model: &str,
    reasoning_effort: ReasoningEffort,
    entered_key: String,
) -> Result<Option<AssessmentProvider>, &'static str> {
    let key = if entered_key.is_empty() {
        let normalized = base_url.trim().trim_end_matches('/');
        if is_loopback_url(base_url) {
            match read_saved_credentials(path) {
                Ok(Some(saved)) if saved.base_url == normalized => saved.key,
                Ok(_) => String::new(),
                Err(_) => return Err("providerStorageError"),
            }
        } else {
            let saved = read_saved_credentials(path)
                .map_err(|_| "providerStorageError")?
                .ok_or("providerInvalid")?;
            // Reuse a key only for its original provider, including the base path.
            if saved.base_url != normalized {
                return Err("providerNeedsKey");
            }
            saved.key
        }
    } else {
        entered_key
    };
    let provider =
        AssessmentProvider::from_settings(base_url, model, reasoning_effort, key.clone())
            .ok_or("providerInvalid")?;
    let credentials = ProviderCredentials {
        base_url: provider.base_url().into(),
        model: provider.model().into(),
        reasoning_effort: provider.configured_reasoning_effort(),
        key,
    };
    write_local_file(path, &credentials).map_err(|_| "providerStorageError")?;
    Ok(Some(provider))
}

fn remove_provider(path: &Path) -> Result<Option<AssessmentProvider>, &'static str> {
    match fs::remove_file(path) {
        Ok(()) => Ok(None),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("providerStorageError"),
    }
}

pub(super) struct ProviderInputs {
    endpoint: Entity<InputState>,
    model: Entity<InputState>,
    /// Saved with the provider; it applies to newly queued OpenAI assessments.
    pub(super) effort: ReasoningEffort,
    secret: Entity<InputState>,
    pub(super) credentials_path: Option<PathBuf>,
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
                        .map_or(OMLX_BASE_URL, |p| p.base_url())
                        .to_owned(),
                )
            }),
            model: cx.new(|cx| {
                InputState::new(window, cx).default_value(facade.map_or_else(
                    || DEFAULT_MODEL.to_owned(),
                    |f| f.state().assessment_model(),
                ))
            }),
            effort: facade.map_or(DEFAULT_REASONING_EFFORT, |f| {
                f.state().assessment_reasoning_effort()
            }),
            secret: cx.new(|cx| InputState::new(window, cx).masked(true)),
            credentials_path: credentials_path(),
            busy: false,
            message: None,
        }
    }
}

impl SettingsDialogView {
    pub(super) fn connection_section(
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
            Some(_) => "providerStorageError",
            None => "providerDefault",
        });
        let field = |label, input, id: &'static str| {
            div()
                .v_flex()
                .gap(px(4.0))
                .child(div().text_label().text_color(p.muted).child(t(label)))
                .child(
                    Input::new(input)
                        .id(id)
                        .aria_label(t(label))
                        .disabled(disabled),
                )
        };
        div()
            .v_flex()
            .gap(px(10.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface_alt)
            .child(
                div()
                    .text_panel()
                    .text_color(p.text)
                    .child(t("providerHeading")),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_label()
                            .text_color(p.muted)
                            .child(t("providerPresets")),
                    )
                    .child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                ActionButton::new("preset-openai-cloud")
                                    .label(t("providerPresetOpenAi"))
                                    .palette(p)
                                    .disabled(disabled)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_provider_preset(
                                            OPENAI_BASE_URL,
                                            DEFAULT_OPENAI_MODEL,
                                            ReasoningEffort::Medium,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                ActionButton::new("preset-anthropic-sonnet")
                                    .label(t("providerPresetAnthropic"))
                                    .palette(p)
                                    .disabled(disabled)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_provider_preset(
                                            ANTHROPIC_BASE_URL,
                                            DEFAULT_ANTHROPIC_MODEL,
                                            DEFAULT_ANTHROPIC_REASONING_EFFORT,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                ActionButton::new("preset-local-omlx")
                                    .label(t("providerPresetOmlx"))
                                    .palette(p)
                                    .disabled(disabled)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_provider_preset(
                                            OMLX_BASE_URL,
                                            DEFAULT_MODEL,
                                            DEFAULT_REASONING_EFFORT,
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_meta()
                            .text_color(p.muted)
                            .child(t("providerPresetHint")),
                    ),
            )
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
            .child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_label()
                            .text_color(p.muted)
                            .child(t("providerEffort")),
                    )
                    .child(
                        RadioGroup::horizontal("assessment-provider-effort-group")
                            .flex_none()
                            .selected_index(
                                ReasoningEffort::ALL
                                    .iter()
                                    .position(|&effort| effort == self.provider.effort),
                            )
                            .children(ReasoningEffort::ALL.map(|effort| t(effort_label(effort))))
                            .disabled(disabled)
                            .on_change(cx.listener(|view, &index: &usize, _, cx| {
                                view.provider.effort = ReasoningEffort::ALL[index];
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_meta()
                            .text_color(p.muted)
                            .child(t("providerEffortHint")),
                    ),
            )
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
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("save-assessment-provider")
                            .icon(crate::ui::icons::ActionIconName::Save)
                            .label(t("providerSave"))
                            .primary()
                            .palette(p)
                            .disabled(disabled || self.facade.is_none())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.change_provider(false, window, cx)
                            })),
                    )
                    .child(
                        ActionButton::new("remove-assessment-provider")
                            .icon(crate::ui::icons::ActionIconName::Delete)
                            .label(t("providerRemove"))
                            .danger()
                            .palette(p)
                            .disabled(disabled || saved.is_none())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.change_provider(true, window, cx)
                            })),
                    ),
            )
            .child(div().text_meta().text_color(p.muted).child(t(status)))
    }

    fn apply_provider_preset(
        &mut self,
        base_url: &str,
        model: &str,
        effort: ReasoningEffort,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.provider
            .endpoint
            .update(cx, |input, cx| input.set_value(base_url, window, cx));
        self.provider
            .model
            .update(cx, |input, cx| input.set_value(model, window, cx));
        self.provider.effort = effort;
        self.provider.message = None;
        cx.notify();
    }

    fn change_provider(&mut self, remove: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        if self.provider.busy {
            return;
        }
        let Some(path) = self.provider.credentials_path.clone() else {
            self.provider.message = Some("providerStorageError");
            cx.notify();
            return;
        };
        let executor = cx.background_executor();
        let task = if remove {
            executor.spawn(async move { remove_provider(&path) })
        } else {
            let base_url = self.provider.endpoint.read(cx).value().to_string();
            let model = self.provider.model.read(cx).value().to_string();
            let effort = self.provider.effort;
            let key = self.provider.secret.read(cx).value().to_string();
            executor.spawn(async move { save_provider(&path, &base_url, &model, effort, key) })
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
                        .map_or(OMLX_BASE_URL, |p| p.base_url())
                        .to_owned();
                    view.provider
                        .endpoint
                        .update(cx, |input, cx| input.set_value(base, window, cx));
                    view.provider.model.update(cx, |input, cx| {
                        input.set_value(facade.state().assessment_model(), window, cx)
                    });
                    view.provider.effort = facade.state().assessment_reasoning_effort();
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn effort_label(effort: ReasoningEffort) -> &'static str {
    match effort {
        ReasoningEffort::Low => "effortLow",
        ReasoningEffort::Medium => "effortMedium",
        ReasoningEffort::High => "effortHigh",
        ReasoningEffort::Xhigh => "effortXhigh",
        ReasoningEffort::Max => "effortMax",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neondojo::match_assessment::{OPENAI_BASE_URL, ProviderKind};

    #[test]
    fn model_changes_keep_the_key_only_on_the_saved_base_url() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("assessment-provider.json");
        let base = "https://example.org/team/v1/";
        save_provider(
            &path,
            base,
            "old-model",
            ReasoningEffort::Max,
            "test.value".into(),
        )
        .unwrap();
        save_provider(
            &path,
            base,
            "new-model",
            ReasoningEffort::Low,
            String::new(),
        )
        .unwrap();
        let saved = read_saved_credentials(&path).unwrap().unwrap();
        assert_eq!(saved.key, "test.value");
        assert_eq!(saved.model, "new-model");
        assert_eq!(saved.reasoning_effort, ReasoningEffort::Low);
        for other in ["https://other.example/v1", "https://example.org/other/v1"] {
            assert_eq!(
                save_provider(
                    &path,
                    other,
                    "new-model",
                    ReasoningEffort::Low,
                    String::new()
                )
                .err(),
                Some("providerNeedsKey"),
            );
        }
        assert_eq!(
            load_credentials(&path).unwrap().unwrap().base_url(),
            "https://example.org/team/v1",
        );
    }

    #[test]
    fn invalid_file_can_be_replaced_or_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("assessment-provider.json");
        for invalid in [
            &b"{}"[..],
            br#"{"base_url":"http://example.org/v1","model":"old-model","key":"test.value"}"#,
        ] {
            fs::write(&path, invalid).unwrap();
            assert!(load_credentials(&path).is_err());
            let restored = save_provider(
                &path,
                OPENAI_BASE_URL,
                "new-model",
                DEFAULT_REASONING_EFFORT,
                "new.key".into(),
            )
            .unwrap()
            .unwrap();
            assert!(restored.configured());
            assert!(load_credentials(&path).unwrap().unwrap().configured());
        }
        fs::write(&path, b"{}").unwrap();
        assert!(remove_provider(&path).unwrap().is_none());
        assert!(remove_provider(&path).unwrap().is_none());
        assert!(load_credentials(&path).unwrap().is_none());
    }

    #[test]
    fn files_saved_before_the_effort_setting_load_with_the_default_effort() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("assessment-provider.json");
        fs::write(
            &path,
            br#"{"base_url":"https://api.openai.com/v1","model":"old-model","key":"test.value"}"#,
        )
        .unwrap();
        let provider = load_credentials(&path).unwrap().unwrap();
        assert_eq!(provider.model(), "old-model");
        assert_eq!(provider.reasoning_effort(), Some(DEFAULT_REASONING_EFFORT));
        fs::write(
            &path,
            br#"{"base_url":"https://api.openai.com/v1","model":"m","reasoning_effort":"minimal","key":"k"}"#,
        )
        .unwrap();
        assert!(load_credentials(&path).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn credential_loading_rejects_symbolic_links() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("assessment-provider.json");
        save_provider(
            &path,
            OPENAI_BASE_URL,
            "new-model",
            DEFAULT_REASONING_EFFORT,
            "new.key".into(),
        )
        .unwrap();
        let link = tmp.path().join("link.json");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(load_credentials(&link).is_err());
    }

    #[test]
    fn local_omlx_loopback_saves_without_requiring_an_api_key() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("assessment-provider.json");
        let saved = save_provider(
            &path,
            OMLX_BASE_URL,
            DEFAULT_MODEL,
            DEFAULT_REASONING_EFFORT,
            String::new(),
        )
        .unwrap()
        .unwrap();
        assert!(saved.configured());
        assert_eq!(saved.base_url(), OMLX_BASE_URL);
        assert_eq!(saved.model(), DEFAULT_MODEL);
        let loaded = load_credentials(&path).unwrap().unwrap();
        assert_eq!(loaded.base_url(), OMLX_BASE_URL);
        assert_eq!(loaded.model(), DEFAULT_MODEL);
    }

    #[test]
    fn anthropic_sonnet_medium_preset_saves_and_loads_with_effort() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("assessment-provider.json");
        let saved = save_provider(
            &path,
            ANTHROPIC_BASE_URL,
            DEFAULT_ANTHROPIC_MODEL,
            DEFAULT_ANTHROPIC_REASONING_EFFORT,
            "sk-ant-test-key".into(),
        )
        .unwrap()
        .unwrap();
        assert!(saved.configured());
        assert_eq!(saved.provider_kind(), ProviderKind::Anthropic);
        assert_eq!(saved.base_url(), ANTHROPIC_BASE_URL);
        assert_eq!(saved.model(), DEFAULT_ANTHROPIC_MODEL);
        assert_eq!(
            saved.reasoning_effort(),
            Some(DEFAULT_ANTHROPIC_REASONING_EFFORT)
        );
        let loaded = load_credentials(&path).unwrap().unwrap();
        assert_eq!(loaded.provider_kind(), ProviderKind::Anthropic);
        assert_eq!(loaded.model(), DEFAULT_ANTHROPIC_MODEL);
        assert_eq!(
            loaded.reasoning_effort(),
            Some(DEFAULT_ANTHROPIC_REASONING_EFFORT)
        );
    }
}
