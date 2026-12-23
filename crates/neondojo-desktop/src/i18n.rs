//! Live `neondojo-i18n` localization state and formatting helpers for GPUI.
//!
//! Synchronizes `LocaleGlobal` with `gpui_kit::component::set_locale` and
//! triggers window refreshes so switching between English (`en`) and German
//! (`de`) updates every visible label, menu item, notice, and `AppError` live.

use gpui_kit::{
    App, AppContext, Entity, Global, SharedString, Window, component::input::InputState,
};
use neondojo::{
    databases::MatchDate,
    domain_error::{DomainError, ErrorKind},
};
use neondojo_i18n::{AppError, I18n, Locale, Param};

/// Localizes an exact match date and preserves the display of a standalone year.
pub(crate) fn format_match_date_medium(locale: Locale, date: MatchDate) -> String {
    date.exact_date().map_or_else(
        || date.to_string(),
        |day| neondojo_i18n::format_naive_date_medium(locale, day),
    )
}

/// Creates an input whose placeholder follows live language changes.
pub(crate) fn localized_input(
    group: &'static str,
    key: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    cx.new(|cx| {
        cx.observe_global_in::<LocaleGlobal>(window, move |input: &mut InputState, window, cx| {
            input.set_placeholder(I18n::t(current_locale(cx), group, key), window, cx);
        })
        .detach();
        InputState::new(window, cx).placeholder(I18n::t(current_locale(cx), group, key))
    })
}

/// Text resolved in the current language each time its view renders.
#[derive(Debug, Clone)]
pub enum UiText {
    Literal(SharedString),
    Localized {
        group: &'static str,
        key: &'static str,
        params: Vec<(&'static str, Param)>,
    },
    Error(AppError),
    Domain(std::sync::Arc<DomainError>),
}

impl UiText {
    pub const fn localized(group: &'static str, key: &'static str) -> Self {
        Self::Localized {
            group,
            key,
            params: Vec::new(),
        }
    }

    pub fn formatted<const N: usize>(
        group: &'static str,
        key: &'static str,
        params: [(&'static str, Param); N],
    ) -> Self {
        Self::Localized {
            group,
            key,
            params: Vec::from(params),
        }
    }

    pub fn resolve(&self, cx: &App) -> SharedString {
        let locale = current_locale(cx);
        match self {
            Self::Literal(text) => text.clone(),
            Self::Localized { group, key, params } if params.is_empty() => {
                I18n::t(locale, group, key).into()
            }
            Self::Localized { group, key, params } => {
                I18n::format(locale, group, key, params).into()
            }
            Self::Error(err) => SharedString::from(format_error(cx, err)),
            Self::Domain(err) => format_domain_error(locale, err).into(),
        }
    }
}

impl From<SharedString> for UiText {
    fn from(value: SharedString) -> Self {
        Self::Literal(value)
    }
}

impl From<String> for UiText {
    fn from(value: String) -> Self {
        Self::Literal(SharedString::from(value))
    }
}

impl From<&'static str> for UiText {
    fn from(value: &'static str) -> Self {
        Self::Literal(SharedString::from(value))
    }
}

impl From<AppError> for UiText {
    fn from(value: AppError) -> Self {
        Self::Error(value)
    }
}

impl From<DomainError> for UiText {
    fn from(error: DomainError) -> Self {
        Self::Domain(error.into())
    }
}

/// Active UI language stored as a GPUI [`Global`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocaleGlobal(pub Locale);

impl Default for LocaleGlobal {
    fn default() -> Self {
        Self(Locale::DEFAULT)
    }
}

impl Global for LocaleGlobal {}

/// Initializes the active language and synchronizes `gpui-kit`'s internal locale.
pub fn init_locale(locale: Locale, cx: &mut App) {
    cx.set_global(LocaleGlobal(locale));
    gpui_kit::component::set_locale(locale.code());
}

/// Switches the active language live, updating `gpui-kit` and refreshing all windows.
pub fn set_locale(locale: Locale, cx: &mut App) {
    let changed = cx
        .try_global::<LocaleGlobal>()
        .is_none_or(|current| current.0 != locale);
    cx.set_global(LocaleGlobal(locale));
    gpui_kit::component::set_locale(locale.code());
    if changed {
        cx.refresh_windows();
    }
}

/// Returns the active [`Locale`] (defaulting to [`Locale::DEFAULT`]).
pub fn current_locale(cx: &App) -> Locale {
    cx.try_global::<LocaleGlobal>()
        .map(|g| g.0)
        .unwrap_or(Locale::DEFAULT)
}

/// Translates `(group, key)` using the active [`Locale`].
pub fn t<'a>(cx: &App, group: &str, key: &'a str) -> &'a str {
    I18n::t(current_locale(cx), group, key)
}

/// Formats `(group, key)` with ICU parameters using the active [`Locale`].
pub fn fmt(cx: &App, group: &str, key: &str, params: &[(&str, Param)]) -> String {
    I18n::format(current_locale(cx), group, key, params)
}

/// Formats a structured [`AppError`] using the active [`Locale`].
pub fn format_error(cx: &App, error: &AppError) -> String {
    I18n::format_error(current_locale(cx), error)
}

/// Formats a backend [`DomainError`] using NeonDojo's `configuration-error`
/// and `configuration-issue` catalogs when structured codes are present.
pub fn format_domain_error(locale: Locale, error: &DomainError) -> String {
    crate::diagnostics::record_domain_error(error);
    let base = match error
        .body
        .code
        .as_deref()
        .and_then(|code| I18n::try_t(locale, "configuration-error", code))
    {
        Some(translated) => translated.to_string(),
        None => untranslated_domain_message(locale, error),
    };

    let Some(issues) = error.body.issues.as_deref() else {
        return base.to_string();
    };
    if issues.is_empty() {
        return base.to_string();
    }

    let details: Vec<String> = issues
        .iter()
        .map(|issue| {
            if let Some(msg) = I18n::try_t(locale, "configuration-issue", &issue.code) {
                if issue.code == "invalid_value" {
                    I18n::format(
                        locale,
                        "configuration-issue",
                        "invalid_value",
                        &[("detail", Param::from(issue.message.as_str()))],
                    )
                } else {
                    msg.to_string()
                }
            } else {
                issue.message.clone()
            }
        })
        .collect();

    format!("{base} {}", details.join(" · "))
}

/// Translates the fixed errors the backend stores for failed jobs; any other
/// stored error is shown as it is.
pub(crate) fn format_job_error_text(locale: Locale, error: &str) -> String {
    if error == neondojo::jobs::NEONGAMMON_PROFILE_UNSUPPORTED_ERROR {
        return I18n::t(
            locale,
            "configuration-error",
            "neongammon_job_profile_unsupported",
        )
        .to_string();
    }
    error.to_string()
}

pub(crate) fn format_task_interruption(
    locale: Locale,
    error: &crate::tokio_bridge::TaskInterrupted,
) -> String {
    tracing::warn!(?error, "Backend task did not complete");
    task_interrupted_message(locale)
}

pub(crate) fn task_interrupted_message(locale: Locale) -> String {
    I18n::t(locale, "app", "error.taskInterrupted").to_string()
}

pub(crate) fn format_facade_task_result<T>(
    locale: Locale,
    result: Result<Result<T, DomainError>, crate::tokio_bridge::TaskInterrupted>,
) -> Result<T, String> {
    match result {
        Ok(result) => result.map_err(|error| format_domain_error(locale, &error)),
        Err(error) => Err(format_task_interruption(locale, &error)),
    }
}

/// Like [`format_facade_task_result`], for a task whose own errors are explained later.
pub(crate) fn flatten_task<T>(
    locale: Locale,
    result: Result<anyhow::Result<T>, crate::tokio_bridge::TaskInterrupted>,
) -> anyhow::Result<T> {
    result.map_err(|error| anyhow::Error::msg(format_task_interruption(locale, &error)))?
}

/// Like [`format_facade_task_result`], for a read that answers through a oneshot channel. A
/// dropped sender means the task panicked, was cancelled or was replaced by a newer read, so
/// callers must discard replies to superseded reads before showing the error.
pub(crate) fn format_facade_reply<T>(
    locale: Locale,
    reply: Result<Result<T, DomainError>, tokio::sync::oneshot::error::RecvError>,
) -> Result<T, String> {
    match reply {
        Ok(result) => result.map_err(|error| format_domain_error(locale, &error)),
        Err(_) => Err(task_interrupted_message(locale)),
    }
}

/// Backend messages without a translated code are English. Outside English, a localized
/// sentence for the error kind leads and the English message follows as the detail.
fn untranslated_domain_message(locale: Locale, error: &DomainError) -> String {
    let detail = error.body.error.trim();
    if locale == Locale::En {
        return detail.to_string();
    }
    let summary = I18n::t(locale, "domain-error", domain_error_kind_key(error.kind));
    if detail.is_empty() {
        return summary.to_string();
    }
    I18n::format(
        locale,
        "domain-error",
        "withDetail",
        &[
            ("summary", Param::from(summary)),
            ("detail", Param::from(detail)),
        ],
    )
}

fn domain_error_kind_key(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::BadRequest => "bad_request",
        ErrorKind::Forbidden => "forbidden",
        ErrorKind::NotFound => "not_found",
        ErrorKind::MethodNotAllowed => "method_not_allowed",
        ErrorKind::RequestTimeout => "request_timeout",
        ErrorKind::Conflict => "conflict",
        ErrorKind::PayloadTooLarge => "payload_too_large",
        ErrorKind::UnsupportedMediaType => "unsupported_media_type",
        ErrorKind::UnprocessableEntity => "unprocessable_entity",
        ErrorKind::TooManyRequests => "too_many_requests",
        ErrorKind::ServiceUnavailable => "service_unavailable",
        ErrorKind::GatewayTimeout => "gateway_timeout",
        ErrorKind::Internal => "internal",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_structured_domain_errors_in_en_and_de() {
        let mut err = DomainError::new(
            ErrorKind::Conflict,
            "A profile with this name already exists",
        );
        err.body.code = Some("duplicate_name".into());

        assert_eq!(
            format_domain_error(Locale::En, &err),
            "A profile with this name already exists."
        );
        assert_ne!(
            format_domain_error(Locale::De, &err),
            format_domain_error(Locale::En, &err)
        );
    }

    #[test]
    fn unsupported_neongammon_sessions_explain_themselves_in_en_and_de() {
        let mut err = DomainError::invalid(
            "This session was saved for NeonGammon 5.0.0, which this NeonDojo release does not include",
        );
        err.body.code = Some("neongammon_profile_unsupported".into());
        let en = format_domain_error(Locale::En, &err);
        let de = format_domain_error(Locale::De, &err);
        assert!(
            en.contains("NeonDojo 2.x") && en.contains("Start a new match"),
            "{en}"
        );
        assert!(
            de.contains("NeonDojo 2.x") && de.contains("neues Match"),
            "{de}"
        );
    }

    #[test]
    fn unsupported_neongammon_jobs_explain_themselves_in_en_and_de() {
        let stored = neondojo::jobs::NEONGAMMON_PROFILE_UNSUPPORTED_ERROR;
        assert_eq!(format_job_error_text(Locale::En, stored), stored);
        let de = format_job_error_text(Locale::De, stored);
        assert!(
            de.contains("NeonDojo 2.x") && de.contains("Starte ihn erneut"),
            "{de}"
        );
        // Other stored errors are shown unchanged in every locale.
        assert_eq!(
            format_job_error_text(Locale::De, "engine crashed"),
            "engine crashed"
        );
    }

    #[test]
    fn uncoded_domain_errors_lead_with_a_localized_kind_outside_english() {
        let err = DomainError::conflict("Deck name already exists");
        assert_eq!(
            format_domain_error(Locale::En, &err),
            "Deck name already exists"
        );
        assert_eq!(
            format_domain_error(Locale::De, &err),
            "Eine andere Änderung ist dazwischengekommen. Details (englisch): Deck name already exists"
        );
        let blank = DomainError::new(ErrorKind::Internal, "  ");
        assert_eq!(
            format_domain_error(Locale::De, &blank),
            "Ein interner Fehler ist aufgetreten."
        );
        // A code without a catalog entry is treated like no code.
        let mut unknown = DomainError::missing();
        unknown.body.code = Some("no_such_code".into());
        assert!(format_domain_error(Locale::De, &unknown).starts_with("Das Element wurde"));
    }

    #[test]
    fn every_error_kind_has_a_summary_in_both_locales() {
        for kind in [
            ErrorKind::BadRequest,
            ErrorKind::Forbidden,
            ErrorKind::NotFound,
            ErrorKind::MethodNotAllowed,
            ErrorKind::RequestTimeout,
            ErrorKind::Conflict,
            ErrorKind::PayloadTooLarge,
            ErrorKind::UnsupportedMediaType,
            ErrorKind::UnprocessableEntity,
            ErrorKind::TooManyRequests,
            ErrorKind::ServiceUnavailable,
            ErrorKind::GatewayTimeout,
            ErrorKind::Internal,
        ] {
            for locale in [Locale::En, Locale::De] {
                let key = domain_error_kind_key(kind);
                assert!(
                    I18n::try_t(locale, "domain-error", key).is_some(),
                    "{locale:?} {key}"
                );
            }
        }
    }
}
