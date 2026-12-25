//! The AI provider settings and the requests made with them. Neither the API
//! key nor the response body of a failed request reaches a log.
//!
//! Default local setup targets Apple Silicon **oMLX + Splash + DFlash2 + Qwen4**
//! at `http://127.0.0.1:8000/v1` (`Qwen4-35B-A3B-4bit`). Remote endpoints remain
//! strictly HTTPS; plain HTTP is permitted solely for loopback hosts
//! (`127.0.0.1`, `localhost`, `::1`).
use super::{
    Assessment,
    protocol::{self, ProviderKind, TextCompletion},
};
use crate::curl::{self, is_loopback_host};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, Instant};

pub const OMLX_BASE_URL: &str = "http://127.0.0.1:8000/v1";
pub const ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com/v1";
pub const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_MODEL: &str = "Qwen4-35B-A3B-4bit";
pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-sonnet-5-6";
pub const DEFAULT_OPENAI_MODEL: &str = "gpt-6.2-sol";
pub const DEFAULT_REASONING_EFFORT: ReasoningEffort = ReasoningEffort::High;
pub const DEFAULT_ANTHROPIC_REASONING_EFFORT: ReasoningEffort = ReasoningEffort::Medium;

/// Reasoning tokens count toward this limit on OpenAI Responses API.
const MAX_OUTPUT_TOKENS: u32 = 40_000;
/// Token budget for full match assessments on Chat Completions (oMLX/Qwen4):
/// comfortably above the server-side 1,536-token thinking cap plus a 650-word JSON report.
const MATCH_CHAT_MAX_TOKENS: u32 = 6_144;
/// Default token budget for single-position checkerplay explanations on oMLX/Qwen4.
pub const POSITION_CHAT_MAX_TOKENS: u32 = 4_096;

/// curl's transfer limit. A match assessment by a local model has none.
const TRANSFER_LIMIT: Duration = Duration::from_secs(600);
const MAX_RESPONSE_BYTES: usize = 256 * 1024;

/// Reasoning effort for the OpenAI Responses API. Compatible Chat Completions
/// providers (such as local oMLX) receive no per-request reasoning override so
/// server-side `model_settings.json` (Splash + DFlash2 + thinking budget) applies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    Low,
    Medium,
    #[default]
    High,
    Xhigh,
    Max,
}

impl ReasoningEffort {
    pub const ALL: [Self; 5] = [Self::Low, Self::Medium, Self::High, Self::Xhigh, Self::Max];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|effort| effort.as_str().eq_ignore_ascii_case(value.trim()))
    }
}

fn valid_api_key_bytes(key: &str) -> bool {
    key.len() <= 8192 && key.bytes().all(|c| c.is_ascii_graphic())
}

/// An immutable assessment destination and the credential associated with it.
/// The key has no `Debug` output, so it cannot reach a log.
#[derive(Clone)]
pub struct AssessmentProvider {
    kind: ProviderKind,
    base_url: String,
    key: Option<String>,
    model: String,
    reasoning_effort: ReasoningEffort,
    /// Optional per-request reasoning effort override for oMLX / OpenAI-compatible
    /// endpoints. `None` by default so server `model_settings.json` governs.
    compat_reasoning_effort: Option<ReasoningEffort>,
    /// Optional per-request oMLX `thinking_budget` token cap (`None` by default).
    thinking_budget: Option<u32>,
}

impl AssessmentProvider {
    /// Validates the complete credential before it is stored or used for requests.
    /// Remote endpoints require `https://` and a non-empty key; loopback endpoints
    /// (`127.0.0.1`, `localhost`, `::1`) also permit `http://` and an empty key.
    pub fn from_settings(
        base_url: &str,
        model: &str,
        reasoning_effort: ReasoningEffort,
        key: String,
    ) -> Option<Self> {
        let base = url::Url::parse(base_url.trim()).ok()?;
        let loopback = is_loopback_host(&base);
        let scheme_ok = base.scheme() == "https" || (base.scheme() == "http" && loopback);
        let key_ok = if loopback {
            valid_api_key_bytes(&key)
        } else {
            !key.is_empty() && valid_api_key_bytes(&key)
        };
        if !scheme_ok
            || base.host_str().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || model.trim().is_empty()
            || model.len() > 256
            || model.chars().any(char::is_control)
            || !key_ok
        {
            return None;
        }
        let base_url = base.as_str().trim_end_matches('/').to_owned();
        let kind = if loopback {
            ProviderKind::Omlx
        } else if base.host_str() == Some("api.anthropic.com") {
            ProviderKind::Anthropic
        } else if base_url == OPENAI_BASE_URL {
            ProviderKind::OpenAi
        } else {
            ProviderKind::OpenAiCompatible
        };
        Some(Self {
            kind,
            base_url,
            model: model.trim().into(),
            key: Some(key),
            reasoning_effort,
            compat_reasoning_effort: None,
            thinking_budget: None,
        })
    }

    /// Zero-config default provider targeting local Apple Silicon oMLX + Splash + DFlash2 + Qwen4.
    #[cfg(test)]
    pub fn local_omlx_default() -> Self {
        Self {
            key: Some(String::new()),
            ..Self::unavailable()
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn provider_kind(&self) -> ProviderKind {
        self.kind
    }

    pub fn unavailable() -> Self {
        Self {
            kind: ProviderKind::Omlx,
            base_url: OMLX_BASE_URL.into(),
            key: None,
            model: DEFAULT_MODEL.into(),
            reasoning_effort: DEFAULT_REASONING_EFFORT,
            compat_reasoning_effort: None,
            thinking_budget: None,
        }
    }

    pub fn from_env_layers<B: AsRef<[u8]>>(dotenvs: &[B]) -> Self {
        Self::from_env_values_layers(
            std::env::var("OMLX_BASE_URL").ok(),
            std::env::var("OMLX_API_KEY").ok(),
            std::env::var("ANTHROPIC_API_KEY").ok(),
            std::env::var("OPENAI_API_KEY").ok(),
            std::env::var("NEONDOJO_ASSESSMENT_MODEL").ok(),
            std::env::var("NEONDOJO_ASSESSMENT_REASONING_EFFORT").ok(),
            dotenvs,
        )
    }

    #[cfg(test)]
    fn from_env_values(key: Option<String>, model: Option<String>, dotenv: &[u8]) -> Self {
        Self::from_env_values_layers(None, None, None, key, model, None, &[dotenv])
    }

    /// Process values win over dotenv layers; an unknown effort counts as unset.
    /// Resolution order:
    /// 1. `OMLX_BASE_URL` or `OMLX_API_KEY` -> local oMLX (default `http://127.0.0.1:8000/v1`, `Qwen4-35B-A3B-4bit`).
    /// 2. `ANTHROPIC_API_KEY` -> Anthropic cloud (`https://api.anthropic.com/v1`, `claude-sonnet-5-6`, effort `medium`).
    /// 3. `OPENAI_API_KEY` -> OpenAI cloud (`https://api.openai.com/v1`, `gpt-6.2-sol`).
    /// 4. None set -> zero-config local oMLX default (`http://127.0.0.1:8000/v1`, `Qwen4-35B-A3B-4bit`).
    fn from_env_values_layers<B: AsRef<[u8]>>(
        omlx_url: Option<String>,
        omlx_key: Option<String>,
        anthropic_key: Option<String>,
        openai_key: Option<String>,
        model: Option<String>,
        effort: Option<String>,
        dotenvs: &[B],
    ) -> Self {
        let mut omlx_url = omlx_url.filter(|value| !value.trim().is_empty());
        let mut omlx_key = omlx_key.filter(|value| !value.trim().is_empty());
        let mut anthropic_key = anthropic_key.filter(|value| !value.trim().is_empty());
        let mut openai_key = openai_key.filter(|value| !value.trim().is_empty());
        let mut model = model.filter(|value| !value.trim().is_empty());
        let mut effort = effort.as_deref().and_then(ReasoningEffort::parse);

        for dotenv in dotenvs {
            for (name, value) in dotenvy::from_read_iter(dotenv.as_ref()).flatten() {
                if value.trim().is_empty() {
                    continue;
                }
                match name.as_str() {
                    "OMLX_BASE_URL" if omlx_url.is_none() => omlx_url = Some(value),
                    "OMLX_API_KEY" if omlx_key.is_none() => omlx_key = Some(value),
                    "ANTHROPIC_API_KEY" if anthropic_key.is_none() => anthropic_key = Some(value),
                    "OPENAI_API_KEY" if openai_key.is_none() => openai_key = Some(value),
                    "NEONDOJO_ASSESSMENT_MODEL" if model.is_none() => model = Some(value),
                    "NEONDOJO_ASSESSMENT_REASONING_EFFORT" if effort.is_none() => {
                        effort = ReasoningEffort::parse(&value);
                    }
                    _ => {}
                }
            }
        }

        let resolved_effort = effort.unwrap_or(DEFAULT_REASONING_EFFORT);

        if omlx_url.is_some() || omlx_key.is_some() {
            let base = omlx_url.unwrap_or_else(|| OMLX_BASE_URL.into());
            let resolved_model = model.unwrap_or_else(|| DEFAULT_MODEL.into());
            let key = omlx_key.unwrap_or_default();
            return Self::from_env_settings(&base, &resolved_model, resolved_effort, key);
        }

        if let Some(key) = anthropic_key {
            let resolved_model = model.unwrap_or_else(|| DEFAULT_ANTHROPIC_MODEL.into());
            let anthropic_effort = effort.unwrap_or(DEFAULT_ANTHROPIC_REASONING_EFFORT);
            return Self::from_env_settings(
                ANTHROPIC_BASE_URL,
                &resolved_model,
                anthropic_effort,
                key,
            );
        }

        if let Some(key) = openai_key {
            let resolved_model = model.unwrap_or_else(|| DEFAULT_OPENAI_MODEL.into());
            return Self::from_env_settings(OPENAI_BASE_URL, &resolved_model, resolved_effort, key);
        }

        // Zero-config local oMLX + Splash + DFlash2 + Qwen4 default.
        let resolved_model = model.unwrap_or_else(|| DEFAULT_MODEL.into());
        Self::from_env_settings(
            OMLX_BASE_URL,
            &resolved_model,
            resolved_effort,
            String::new(),
        )
    }

    /// Without usable settings the provider stays unconfigured.
    fn from_env_settings(
        base_url: &str,
        model: &str,
        effort: ReasoningEffort,
        key: String,
    ) -> Self {
        Self::from_settings(base_url, model, effort, key).unwrap_or_else(|| {
            tracing::warn!("The AI provider settings in the environment are invalid");
            Self::unavailable()
        })
    }

    #[cfg(test)]
    pub(crate) fn with_key(key: &str) -> Self {
        Self::from_settings(
            OPENAI_BASE_URL,
            DEFAULT_OPENAI_MODEL,
            DEFAULT_REASONING_EFFORT,
            key.into(),
        )
        .unwrap_or_else(Self::unavailable)
    }

    pub fn configured(&self) -> bool {
        self.key.is_some()
    }

    /// Return a new validated provider applying optional CLI/runtime overrides.
    /// Without `api_key`, the existing key is kept only for the same base URL,
    /// as the desktop settings do: another loopback server gets an empty key,
    /// and another remote provider is rejected until it is given its own key.
    pub fn with_overrides(
        &self,
        base_url: Option<&str>,
        model: Option<&str>,
        api_key: Option<String>,
    ) -> Option<Self> {
        let url = base_url.unwrap_or(&self.base_url);
        let model = model.unwrap_or(&self.model);
        let same_base_url = url::Url::parse(url.trim())
            .is_ok_and(|parsed| parsed.as_str().trim_end_matches('/') == self.base_url);
        let key = match api_key {
            Some(key) => key,
            None if same_base_url => self.key.clone().unwrap_or_default(),
            None => String::new(),
        };
        let mut updated = Self::from_settings(url, model, self.reasoning_effort, key)?;
        updated.compat_reasoning_effort = self.compat_reasoning_effort;
        updated.thinking_budget = self.thinking_budget;
        Some(updated)
    }

    /// Apply optional per-request reasoning effort and oMLX thinking-budget overrides.
    /// When left `None` on oMLX / OpenAI-compatible providers, no thinking override is
    /// sent so server-side `model_settings.json` governs cleanly.
    pub fn with_thinking_overrides(
        mut self,
        reasoning_effort: Option<ReasoningEffort>,
        thinking_budget: Option<u32>,
    ) -> Self {
        if let Some(effort) = reasoning_effort {
            self.reasoning_effort = effort;
            if !self.kind.takes_effort() {
                self.compat_reasoning_effort = Some(effort);
            }
        }
        if thinking_budget.is_some() {
            self.thinking_budget = thinking_budget;
        }
        self
    }

    pub fn thinking_budget(&self) -> Option<u32> {
        self.thinking_budget
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    /// The configured effort, kept for every provider so Settings can show it.
    pub fn configured_reasoning_effort(&self) -> ReasoningEffort {
        self.reasoning_effort
    }

    /// The effort a new job records and sends. Always applies to OpenAI Responses API
    /// and Anthropic Messages API; only applies to oMLX / compatible endpoints when an
    /// explicit per-request override was attached via `with_thinking_overrides`.
    pub fn reasoning_effort(&self) -> Option<ReasoningEffort> {
        if self.kind.takes_effort() {
            Some(self.reasoning_effort)
        } else {
            self.compat_reasoning_effort
        }
    }

    /// Assess a match. `model` and `effort` are those its job recorded.
    pub(super) async fn generate(
        &self,
        model: &str,
        effort: Option<ReasoningEffort>,
        prompt: &str,
        input: &Value,
    ) -> Result<Assessment, &'static str> {
        parse_report(&self.report_reply(model, effort, prompt, input).await?.text)
    }

    /// The unparsed reply to a match assessment, with telemetry.
    pub(super) async fn report_reply(
        &self,
        model: &str,
        effort: Option<ReasoningEffort>,
        prompt: &str,
        input: &Value,
    ) -> Result<TextCompletion, &'static str> {
        let (default_effort, max_tokens) = match self.kind {
            ProviderKind::OpenAi => (ReasoningEffort::Low, MAX_OUTPUT_TOKENS),
            _ => (DEFAULT_ANTHROPIC_REASONING_EFFORT, MATCH_CHAT_MAX_TOKENS),
        };
        self.complete(
            protocol::Request {
                model,
                effort: effort.unwrap_or(default_effort),
                compat_effort: self.compat_reasoning_effort,
                thinking_budget: self.thinking_budget,
                system: prompt,
                user: &input.to_string(),
                max_tokens,
                schema: Some(protocol::report_schema()),
            },
            self.assessment_limit(),
        )
        .await
        .map_err(Failure::code)
    }

    /// Generate a plain text / Markdown completion (used by the single-position
    /// checkerplay explainer and the NeonJudge batch runner) with full telemetry.
    pub async fn generate_text(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        max_tokens: Option<u32>,
    ) -> Result<TextCompletion, String> {
        let mut max_tokens = max_tokens.unwrap_or(POSITION_CHAT_MAX_TOKENS);
        if self.kind.takes_effort() {
            // Reasoning counts toward the limit.
            max_tokens = max_tokens.max(POSITION_CHAT_MAX_TOKENS);
        }
        self.complete(
            protocol::Request {
                model: &self.model,
                effort: self.reasoning_effort,
                compat_effort: self.compat_reasoning_effort,
                thinking_budget: self.thinking_budget,
                system: system_prompt,
                user: user_prompt,
                max_tokens,
                schema: None,
            },
            Some(TRANSFER_LIMIT),
        )
        .await
        .map_err(|failure| match failure {
            Failure::NotConfigured => "AI provider is not configured".to_owned(),
            Failure::TimedOut => "AI request timed out".to_owned(),
            Failure::Request => format!("Provider request failed ({})", failure.code()),
            Failure::Reply(code) => format!("Invalid {} payload ({code})", self.kind.api_name()),
        })
    }

    /// How long a match assessment may take. A local model costs nothing while
    /// it works and can need far longer than a remote one, so it runs until it
    /// answers or the job is cancelled.
    fn assessment_limit(&self) -> Option<Duration> {
        (!curl::is_loopback_url(&self.base_url)).then_some(TRANSFER_LIMIT)
    }

    async fn complete(
        &self,
        request: protocol::Request<'_>,
        max_time: Option<Duration>,
    ) -> Result<TextCompletion, Failure> {
        let secret = self.key.as_deref().ok_or(Failure::NotConfigured)?;
        let started = Instant::now();
        let raw = curl::send(curl::Request {
            endpoint: &format!("{}/{}", self.base_url, self.kind.path()),
            headers: &self.kind.headers(secret),
            body: Some(&self.kind.body(&request).to_string()),
            max_time,
            max_bytes: MAX_RESPONSE_BYTES,
        })
        .await
        .map_err(Failure::from)?;
        let latency_ms = started.elapsed().as_millis() as u64;
        self.kind.parse(&raw, latency_ms).map_err(Failure::Reply)
    }
}

pub(super) fn parse_report(reply: &str) -> Result<Assessment, &'static str> {
    serde_json::from_str(protocol::strip_markdown_json_fence(reply)).map_err(|_| "invalid_report")
}

/// Why a provider returned no usable reply.
#[derive(Clone, Copy)]
enum Failure {
    NotConfigured,
    TimedOut,
    Request,
    /// The code of the problem in the reply.
    Reply(&'static str),
}

impl Failure {
    /// The code stored with a failed assessment.
    fn code(self) -> &'static str {
        match self {
            Self::NotConfigured => "not_configured",
            Self::TimedOut | Self::Request => "provider",
            Self::Reply(code) => code,
        }
    }
}

/// Logs the error without text from the response.
impl From<curl::Error> for Failure {
    fn from(error: curl::Error) -> Self {
        match error {
            curl::Error::TimedOut => {
                tracing::warn!("AI assessment exceeded the request deadline");
                return Self::TimedOut;
            }
            curl::Error::TooLarge => {
                tracing::warn!("AI assessment response exceeded the size limit");
            }
            curl::Error::Io(error) => {
                tracing::warn!(kind = ?error.kind(), "AI assessment transport I/O failed");
            }
            curl::Error::Failed(failed) => tracing::warn!(
                http_status = failed.status,
                curl_exit = ?failed.exit,
                provider_code = protocol::provider_error_code(&failed.body),
                "AI assessment request failed"
            ),
        }
        Self::Request
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn desktop_dotenv_configures_omlx_and_openai_and_respects_exported_settings() {
        // Explicit OMLX env vars configure local oMLX + Qwen4
        let omlx_dotenv = b"OMLX_BASE_URL=http://127.0.0.1:8000/v1\nOMLX_API_KEY=local-secret\n";
        let omlx = AssessmentProvider::from_env_values_layers(
            None,
            None,
            None,
            None,
            None,
            None,
            &[omlx_dotenv.as_slice()],
        );
        assert!(omlx.configured());
        assert_eq!(omlx.base_url(), OMLX_BASE_URL);
        assert_eq!(omlx.model(), DEFAULT_MODEL);
        assert_eq!(omlx.key.as_deref(), Some("local-secret"));
        assert_eq!(omlx.provider_kind(), ProviderKind::Omlx);

        // No env vars at all -> zero-config local oMLX default
        let zero_cfg = AssessmentProvider::from_env_values_layers(
            None,
            None,
            None,
            None,
            None,
            None,
            &[b"".as_slice()],
        );
        assert!(zero_cfg.configured());
        assert_eq!(zero_cfg.base_url(), OMLX_BASE_URL);
        assert_eq!(zero_cfg.model(), DEFAULT_MODEL);

        // Explicit ANTHROPIC_API_KEY without OMLX_* uses Claude Sonnet 5.6 (effort: medium)
        let anthropic_dotenv = b"ANTHROPIC_API_KEY=sk-ant-test-123\n";
        let anthropic = AssessmentProvider::from_env_values_layers(
            None,
            None,
            None,
            None,
            None,
            None,
            &[anthropic_dotenv.as_slice()],
        );
        assert!(anthropic.configured());
        assert_eq!(anthropic.base_url(), ANTHROPIC_BASE_URL);
        assert_eq!(anthropic.model(), DEFAULT_ANTHROPIC_MODEL);
        assert_eq!(
            anthropic.reasoning_effort(),
            Some(DEFAULT_ANTHROPIC_REASONING_EFFORT)
        );
        assert_eq!(anthropic.provider_kind(), ProviderKind::Anthropic);

        // Explicit OPENAI_API_KEY without OMLX_* or ANTHROPIC_* uses OpenAI cloud
        let dotenv = b"export OPENAI_API_KEY='sk-test-file' # assessment\nNEONDOJO_ASSESSMENT_MODEL=file-model\n";
        let file = AssessmentProvider::from_env_values(None, None, dotenv);
        assert!(file.configured());
        assert_eq!(file.base_url(), OPENAI_BASE_URL);
        assert_eq!(file.model(), "file-model");

        let overrides = AssessmentProvider::from_env_values(
            Some("sk-test-process".into()),
            Some("process-model".into()),
            dotenv,
        );
        assert!(overrides.key.as_deref() == Some("sk-test-process"));
        assert_eq!(overrides.model(), "process-model");
        assert!(
            !AssessmentProvider::from_env_values(None, None, b"OPENAI_API_KEY='two words'")
                .configured()
        );

        let fallback = AssessmentProvider::from_env_values_layers(
            None,
            None,
            None,
            Some("   ".into()),
            Some(String::new()),
            None,
            &[
                b"NEONDOJO_ASSESSMENT_MODEL=first-layer-model\nOPENAI_API_KEY=\n".as_slice(),
                b"OPENAI_API_KEY=sk-second-layer\nNEONDOJO_ASSESSMENT_MODEL=second-layer-model\n"
                    .as_slice(),
            ],
        );
        assert_eq!(fallback.key.as_deref(), Some("sk-second-layer"));
        assert_eq!(fallback.model(), "first-layer-model");
    }

    #[test]
    fn environment_reasoning_effort_prefers_the_process_and_ignores_unknown_values() {
        let effort = |process: Option<&str>, dotenv: &[u8]| {
            AssessmentProvider::from_env_values_layers(
                None,
                None,
                None,
                Some("sk-test".into()),
                None,
                process.map(Into::into),
                &[dotenv],
            )
            .configured_reasoning_effort()
        };
        let file = b"NEONDOJO_ASSESSMENT_REASONING_EFFORT=XHigh\n";
        assert_eq!(effort(None, file), ReasoningEffort::Xhigh);
        assert_eq!(effort(Some(" medium "), file), ReasoningEffort::Medium);
        assert_eq!(effort(Some("minimal"), file), ReasoningEffort::Xhigh);
        assert_eq!(effort(None, b""), DEFAULT_REASONING_EFFORT);
        for value in ReasoningEffort::ALL {
            assert_eq!(ReasoningEffort::parse(value.as_str()), Some(value));
            assert_eq!(
                serde_json::to_value(value).unwrap(),
                json!(value.as_str()),
                "API and request spelling agree"
            );
        }
    }

    #[test]
    fn openai_and_anthropic_jobs_record_a_reasoning_effort() {
        let openai = AssessmentProvider::from_settings(
            OPENAI_BASE_URL,
            "model",
            ReasoningEffort::Max,
            "token".into(),
        )
        .unwrap();
        assert_eq!(openai.reasoning_effort(), Some(ReasoningEffort::Max));
        let anthropic = AssessmentProvider::from_settings(
            ANTHROPIC_BASE_URL,
            DEFAULT_ANTHROPIC_MODEL,
            DEFAULT_ANTHROPIC_REASONING_EFFORT,
            "sk-ant-test".into(),
        )
        .unwrap();
        assert_eq!(
            anthropic.reasoning_effort(),
            Some(DEFAULT_ANTHROPIC_REASONING_EFFORT)
        );
        assert_eq!(anthropic.provider_kind(), ProviderKind::Anthropic);
        let omlx = AssessmentProvider::local_omlx_default();
        assert_eq!(omlx.reasoning_effort(), None);
        let compatible = AssessmentProvider::from_settings(
            "https://example.org/v1",
            "model",
            ReasoningEffort::Max,
            "token".into(),
        )
        .unwrap();
        assert_eq!(compatible.reasoning_effort(), None);
        assert_eq!(
            compatible.configured_reasoning_effort(),
            ReasoningEffort::Max
        );
    }

    #[test]
    fn omlx_per_request_thinking_overrides_are_omitted_by_default_and_serialized_when_set() {
        let default_omlx = AssessmentProvider::local_omlx_default();
        assert_eq!(default_omlx.reasoning_effort(), None);
        assert_eq!(default_omlx.thinking_budget(), None);

        let payload = |provider: &AssessmentProvider| {
            provider.kind.body(&protocol::Request {
                model: &provider.model,
                effort: provider.reasoning_effort,
                compat_effort: provider.compat_reasoning_effort,
                thinking_budget: provider.thinking_budget,
                system: "sys",
                user: "usr",
                max_tokens: 4096,
                schema: None,
            })
        };
        let default_payload = payload(&default_omlx);
        assert!(default_payload.get("reasoning_effort").is_none());
        assert!(default_payload.get("thinking_budget").is_none());
        assert!(default_payload.get("enable_thinking").is_none());
        assert!(default_payload.get("chat_template_kwargs").is_none());

        let high_omlx = default_omlx
            .clone()
            .with_thinking_overrides(Some(ReasoningEffort::High), Some(6144));
        assert_eq!(high_omlx.reasoning_effort(), Some(ReasoningEffort::High));
        assert_eq!(high_omlx.thinking_budget(), Some(6144));

        // Preserved across URL/model overrides
        let kept = high_omlx
            .with_overrides(None, Some("gemma4-27b"), None)
            .unwrap();
        assert_eq!(kept.reasoning_effort(), Some(ReasoningEffort::High));
        assert_eq!(kept.thinking_budget(), Some(6144));

        let override_payload = payload(&high_omlx);
        assert_eq!(override_payload["reasoning_effort"], "high");
        assert_eq!(
            override_payload["chat_template_kwargs"]["reasoning_effort"],
            "high"
        );
        assert_eq!(override_payload["thinking_budget"], 6144);
        assert_eq!(override_payload["enable_thinking"], true);

        let disabled_thinking = payload(&default_omlx.with_thinking_overrides(None, Some(0)));
        assert_eq!(disabled_thinking["thinking_budget"], 0);
        assert_eq!(disabled_thinking["enable_thinking"], false);
        assert!(disabled_thinking.get("reasoning_effort").is_none());

        // Anthropic / OpenAI providers accept reasoning_effort override without setting compat fields
        let anthropic = AssessmentProvider::from_settings(
            ANTHROPIC_BASE_URL,
            DEFAULT_ANTHROPIC_MODEL,
            ReasoningEffort::Medium,
            "sk-ant-test".into(),
        )
        .unwrap()
        .with_thinking_overrides(Some(ReasoningEffort::High), None);
        assert_eq!(anthropic.reasoning_effort(), Some(ReasoningEffort::High));
        assert_eq!(anthropic.compat_reasoning_effort, None);
    }

    #[test]
    fn only_a_plausible_key_counts_as_configured_for_remote_while_loopback_allows_empty() {
        // The same keys count for every provider and source.
        for key in ["sk-test_1", "sk-test.1/2+3=", "quote\""] {
            assert!(AssessmentProvider::with_key(key).configured());
            let env = AssessmentProvider::from_env_values(Some(key.into()), None, b"");
            assert_eq!(env.key.as_deref(), Some(key));
            assert_eq!(env.provider_kind(), ProviderKind::OpenAi);
        }
        for key in ["", "two words", "line\nbreak", "schlüssel"] {
            assert!(!AssessmentProvider::with_key(key).configured(), "{key:?}");
        }
        assert!(!AssessmentProvider::unavailable().configured());
        assert!(
            AssessmentProvider::from_settings(
                OMLX_BASE_URL,
                DEFAULT_MODEL,
                DEFAULT_REASONING_EFFORT,
                String::new()
            )
            .is_some()
        );
        assert!(
            AssessmentProvider::from_settings(
                "http://localhost:8000/v1",
                DEFAULT_MODEL,
                DEFAULT_REASONING_EFFORT,
                "local-key".into()
            )
            .is_some()
        );
    }

    #[test]
    fn only_a_remote_match_assessment_has_a_time_limit() {
        let limit = |url: &str| {
            AssessmentProvider::from_settings(
                url,
                DEFAULT_MODEL,
                DEFAULT_REASONING_EFFORT,
                "key".into(),
            )
            .unwrap()
            .assessment_limit()
        };
        assert_eq!(limit(OMLX_BASE_URL), None);
        assert_eq!(limit("http://localhost:8000/v1"), None);
        for url in [
            OPENAI_BASE_URL,
            ANTHROPIC_BASE_URL,
            "https://other.example/v1",
        ] {
            assert_eq!(limit(url), Some(TRANSFER_LIMIT), "{url}");
        }
    }

    #[test]
    fn overrides_keep_the_key_only_for_the_same_base_url() {
        let openai = AssessmentProvider::with_key("sk-secret");

        // Same destination (also spelled with a trailing slash): the key stays.
        for url in [
            None,
            Some(OPENAI_BASE_URL),
            Some("https://api.openai.com/v1/"),
        ] {
            let kept = openai
                .with_overrides(url, Some("other-model"), None)
                .unwrap();
            assert_eq!(kept.key.as_deref(), Some("sk-secret"), "{url:?}");
            assert_eq!(kept.model(), "other-model");
        }

        // Another remote host needs its own key instead of receiving this one.
        assert!(
            openai
                .with_overrides(Some("https://other.example/v1"), None, None)
                .is_none()
        );
        let explicit = openai
            .with_overrides(
                Some("https://other.example/v1"),
                None,
                Some("other-key".into()),
            )
            .unwrap();
        assert_eq!(explicit.key.as_deref(), Some("other-key"));

        // A loopback server gets no key unless one is given for it.
        let local = openai
            .with_overrides(Some(OMLX_BASE_URL), None, None)
            .unwrap();
        assert_eq!(local.key.as_deref(), Some(""));

        // A loopback key never follows the provider to a remote host either.
        let omlx = AssessmentProvider::from_settings(
            OMLX_BASE_URL,
            DEFAULT_MODEL,
            DEFAULT_REASONING_EFFORT,
            "local-secret".into(),
        )
        .unwrap();
        assert!(
            omlx.with_overrides(Some("https://other.example/v1"), None, None)
                .is_none()
        );
        let other_port = omlx
            .with_overrides(Some("http://127.0.0.1:8001/v1"), None, None)
            .unwrap();
        assert_eq!(other_port.key.as_deref(), Some(""));
    }

    #[test]
    fn saved_provider_binds_a_key_to_https_or_loopback_http() {
        let provider = AssessmentProvider::from_settings(
            "https://example.org/api/v1/",
            " custom-model ",
            ReasoningEffort::Low,
            "test.token".into(),
        )
        .unwrap();
        assert_eq!(provider.base_url(), "https://example.org/api/v1");
        assert_eq!(provider.model(), "custom-model");
        for invalid in [
            "http://example.org/v1",
            "https://user:pass@example.org",
            "file:///tmp/file",
            "https://example.org/v1?key=secret",
            "https://example.org/#fragment",
        ] {
            assert!(
                AssessmentProvider::from_settings(
                    invalid,
                    "model",
                    DEFAULT_REASONING_EFFORT,
                    "token".into()
                )
                .is_none(),
                "expected invalid: {invalid}"
            );
        }
        assert!(
            AssessmentProvider::from_settings(
                OPENAI_BASE_URL,
                "model",
                DEFAULT_REASONING_EFFORT,
                "token\n".into()
            )
            .is_none()
        );
    }

    #[test]
    fn the_address_decides_the_provider_kind() {
        for (url, kind) in [
            ("http://localhost:8000/v1", ProviderKind::Omlx),
            ("https://127.0.0.1/v1", ProviderKind::Omlx),
            ("https://API.anthropic.com/v1/", ProviderKind::Anthropic),
            (OPENAI_BASE_URL, ProviderKind::OpenAi),
            // Only the exact address has the Responses API.
            ("https://api.openai.com/v2", ProviderKind::OpenAiCompatible),
            ("https://example.org/v1", ProviderKind::OpenAiCompatible),
        ] {
            let provider = AssessmentProvider::from_settings(
                url,
                "model",
                DEFAULT_REASONING_EFFORT,
                "token".into(),
            )
            .unwrap();
            assert_eq!(provider.provider_kind(), kind, "{url}");
        }
    }
}
