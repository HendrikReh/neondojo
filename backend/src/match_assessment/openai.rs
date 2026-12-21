//! The browser never receives the API key or the upstream response body.
//!
//! Default local setup targets Apple Silicon **oMLX + Splash + DFlash2 + Qwen4**
//! at `http://127.0.0.1:8000/v1` (`Qwen4-35B-A3B-4bit`). Remote endpoints remain
//! strictly HTTPS; plain HTTP is permitted solely for loopback hosts
//! (`127.0.0.1`, `localhost`, `::1`).
use super::{Assessment, TopicName};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const OMLX_BASE_URL: &str = "http://127.0.0.1:8000/v1";
pub const ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com/v1";
pub const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_MODEL: &str = "Qwen4-35B-A3B-4bit";
pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-sonnet-5-5";
pub const DEFAULT_OPENAI_MODEL: &str = "gpt-6.2-sol";
pub const DEFAULT_REASONING_EFFORT: ReasoningEffort = ReasoningEffort::High;
pub const DEFAULT_ANTHROPIC_REASONING_EFFORT: ReasoningEffort = ReasoningEffort::Medium;
const ANTHROPIC_API_VERSION: &str = "2023-06-01";

/// Reasoning tokens count toward this limit on OpenAI Responses API.
const MAX_OUTPUT_TOKENS: u32 = 40_000;
/// Token budget for full match assessments on Chat Completions (oMLX/Qwen4):
/// comfortably above the server-side 1,536-token thinking cap plus a 650-word JSON report.
const MATCH_CHAT_MAX_TOKENS: u32 = 6_144;
/// Default token budget for single-position checkerplay explanations on oMLX/Qwen4.
pub const POSITION_CHAT_MAX_TOKENS: u32 = 4_096;
const CHAT_TEMPERATURE: f64 = 0.2;

/// curl's transfer limit.
const TRANSFER_SECONDS: u64 = 600;
/// The overall request deadline, which must end before the job lease expires.
pub(super) const REQUEST_DEADLINE_SECONDS: u64 = TRANSFER_SECONDS + 5;
const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const HTTP_STATUS_BYTES: usize = 4;

/// Telemetry captured alongside an LLM response (used for NeonJudge trace exports).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GenerationTelemetry {
    pub thinking_trace: Option<String>,
    pub latency_ms: u64,
    pub tokens_per_sec: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub thinking_tokens: u64,
}

/// Plain text / Markdown completion with captured telemetry.
#[derive(Debug, Clone)]
pub struct TextCompletion {
    pub text: String,
    pub telemetry: GenerationTelemetry,
}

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

/// True for Anthropic's Messages API (`https://api.anthropic.com/v1`).
pub fn is_anthropic_url(base_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(base_url.trim()) else {
        return false;
    };
    parsed
        .host_str()
        .is_some_and(|host| host.eq_ignore_ascii_case("api.anthropic.com"))
}

/// True for Claude 4.7+ and 5.x models (and fable/mythos): these reject `temperature`
/// and take adaptive thinking + `output_config.effort` instead.
pub(crate) fn anthropic_uses_adaptive_thinking(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("claude-") else {
        return false;
    };
    let mut parts = rest.split('-');
    let Some(family) = parts.next() else {
        return false;
    };
    if matches!(family, "fable" | "mythos") {
        return true;
    }
    if !matches!(family, "opus" | "sonnet" | "haiku") {
        return false;
    }
    let Some(major) = parts.next().and_then(|s| s.parse::<u32>().ok()) else {
        return false;
    };
    let minor = parts
        .next()
        .filter(|s| s.len() <= 2)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    major >= 5 || (major == 4 && minor >= 7)
}

/// True only for loopback hosts where local unencrypted HTTP (e.g. oMLX) is allowed.
pub fn is_loopback_url(base_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(base_url.trim()) else {
        return false;
    };
    is_loopback_host(&parsed)
}

fn is_loopback_host(url: &url::Url) -> bool {
    matches!(
        url.host_str(),
        Some("127.0.0.1" | "localhost" | "[::1]" | "::1")
    )
}

fn valid_api_key_bytes(key: &str) -> bool {
    key.len() <= 8192 && key.bytes().all(|c| c.is_ascii_graphic())
}

/// An immutable assessment destination and the credential associated with it.
/// The key has no `Debug` output, so it cannot reach a log.
#[derive(Clone)]
pub struct AssessmentProvider {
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
        Some(Self {
            base_url: base.as_str().trim_end_matches('/').to_owned(),
            model: model.trim().into(),
            key: Some(key),
            reasoning_effort,
            compat_reasoning_effort: None,
            thinking_budget: None,
        })
    }

    /// Zero-config default provider targeting local Apple Silicon oMLX + Splash + DFlash2 + Qwen4.
    pub fn local_omlx_default() -> Self {
        Self {
            base_url: OMLX_BASE_URL.into(),
            key: Some(String::new()),
            model: DEFAULT_MODEL.into(),
            reasoning_effort: DEFAULT_REASONING_EFFORT,
            compat_reasoning_effort: None,
            thinking_budget: None,
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn is_loopback(&self) -> bool {
        is_loopback_url(&self.base_url)
    }

    pub fn provider_kind(&self) -> &'static str {
        if self.is_loopback() {
            "omlx"
        } else if is_anthropic_url(&self.base_url) {
            "anthropic"
        } else if self.base_url == OPENAI_BASE_URL {
            "openai"
        } else {
            "openai_compatible"
        }
    }

    pub fn unavailable() -> Self {
        Self {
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
    /// 2. `ANTHROPIC_API_KEY` -> Anthropic cloud (`https://api.anthropic.com/v1`, `claude-sonnet-5-5`, effort `medium`).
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
            return Self::from_settings(&base, &resolved_model, resolved_effort, key)
                .unwrap_or_else(Self::unavailable);
        }

        if let Some(key) = anthropic_key {
            let resolved_model = model.unwrap_or_else(|| DEFAULT_ANTHROPIC_MODEL.into());
            let anthropic_effort = effort.unwrap_or(DEFAULT_ANTHROPIC_REASONING_EFFORT);
            return Self::from_settings(ANTHROPIC_BASE_URL, &resolved_model, anthropic_effort, key)
                .unwrap_or_else(Self::unavailable);
        }

        if let Some(key) = openai_key {
            let resolved_model = model.unwrap_or_else(|| DEFAULT_OPENAI_MODEL.into());
            return Self::new_openai(Some(key), Some(resolved_model), Some(resolved_effort));
        }

        // Zero-config local oMLX + Splash + DFlash2 + Qwen4 default.
        let resolved_model = model.unwrap_or_else(|| DEFAULT_MODEL.into());
        Self::from_settings(
            OMLX_BASE_URL,
            &resolved_model,
            resolved_effort,
            String::new(),
        )
        .unwrap_or_else(Self::unavailable)
    }

    fn new_openai(
        key: Option<String>,
        model: Option<String>,
        effort: Option<ReasoningEffort>,
    ) -> Self {
        Self {
            base_url: OPENAI_BASE_URL.into(),
            key: key.filter(|value| {
                !value.is_empty()
                    && value
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            }),
            model: model
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_OPENAI_MODEL.into()),
            reasoning_effort: effort.unwrap_or(DEFAULT_REASONING_EFFORT),
            compat_reasoning_effort: None,
            thinking_budget: None,
        }
    }

    pub(crate) fn with_key(key: &str) -> Self {
        Self::new_openai(Some(key.into()), None, None)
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
            if self.base_url != OPENAI_BASE_URL && !is_anthropic_url(&self.base_url) {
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
        if self.base_url == OPENAI_BASE_URL || is_anthropic_url(&self.base_url) {
            Some(self.reasoning_effort)
        } else {
            self.compat_reasoning_effort
        }
    }

    pub(super) async fn generate(
        &self,
        model: &str,
        effort: Option<ReasoningEffort>,
        prompt: &str,
        input: &Value,
    ) -> Result<Assessment, &'static str> {
        let secret = self.key.as_deref().ok_or("not_configured")?;
        let (assessment, _telemetry) = generate(
            secret,
            &self.base_url,
            model,
            effort,
            self.compat_reasoning_effort,
            self.thinking_budget,
            prompt,
            input,
        )
        .await?;
        Ok(assessment)
    }

    /// Generate a plain text / Markdown completion (used by the single-position
    /// checkerplay explainer and the NeonJudge batch runner) with full telemetry.
    pub async fn generate_text(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        max_tokens: Option<u32>,
    ) -> Result<TextCompletion, String> {
        let secret = self
            .key
            .as_deref()
            .ok_or_else(|| "AI provider is not configured".to_owned())?;
        let responses = self.base_url == OPENAI_BASE_URL;
        let anthropic = is_anthropic_url(&self.base_url);
        let endpoint = format!(
            "{}/{}",
            self.base_url,
            if responses {
                "responses"
            } else if anthropic {
                "messages"
            } else {
                "chat/completions"
            }
        );
        let budget = max_tokens.unwrap_or(POSITION_CHAT_MAX_TOKENS);
        let payload = if responses {
            json!({
                "model": self.model,
                "reasoning": {"effort": self.reasoning_effort.as_str()},
                "store": false,
                "max_output_tokens": budget.max(POSITION_CHAT_MAX_TOKENS),
                "instructions": system_prompt,
                "input": user_prompt,
            })
        } else if anthropic {
            anthropic_request(
                &self.model,
                Some(self.reasoning_effort),
                system_prompt,
                user_prompt,
                budget.max(POSITION_CHAT_MAX_TOKENS),
            )
        } else {
            chat_text_request(
                &self.model,
                system_prompt,
                user_prompt,
                budget,
                self.compat_reasoning_effort,
                self.thinking_budget,
            )
        };
        let body = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        let config =
            build_curl_config_for(&self.base_url, secret, &body).map_err(|e| e.to_owned())?;
        let loopback = self.is_loopback();
        let started = Instant::now();
        let raw_body = tokio::time::timeout(
            Duration::from_secs(REQUEST_DEADLINE_SECONDS),
            send_raw(config, &endpoint, loopback),
        )
        .await
        .map_err(|_| "AI request timed out".to_owned())?
        .map_err(|code| format!("Provider request failed ({code})"))?;
        let latency_ms = started.elapsed().as_millis() as u64;
        if responses {
            parse_responses_text(&raw_body, latency_ms)
                .map_err(|code| format!("Invalid Responses payload ({code})"))
        } else if anthropic {
            parse_anthropic_text(&raw_body, latency_ms)
                .map_err(|code| format!("Invalid Anthropic payload ({code})"))
        } else {
            parse_chat_text(&raw_body, latency_ms)
                .map_err(|code| format!("Invalid Chat Completions payload ({code})"))
        }
    }
}

fn report_schema() -> Value {
    let string = json!({"type":"string"});
    let object = |properties: Value| {
        let required = properties
            .as_object()
            .map(|map| map.keys().cloned().collect::<Vec<_>>());
        json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
    };
    let list =
        |items, description: &str| json!({"type":"array","items":items,"description":description});
    let reference =
        json!({"type":"string","description":"An exact evidence_ref from decision_evidence."});
    object(json!({
        "summary": string,
        "next_match_focus": string,
        "topics": list(object(json!({
            "topic": json!({"type": "string", "enum": TopicName::ALL}),
            "observation":string,
            "evidence_refs":list(reference.clone(), "Zero to three references whose topics include this topic.")
        })), "Exactly one entry for each topic in the enum, including topics with no evidence."),
        "key_decisions": list(object(json!({
            "evidence_ref":reference,"explanation":string,"next_question":string
        })), "Up to three distinct decisions."),
        "training": list(object(json!({
            "focus":string,"exercise":string,"success_criterion":string,
            "evidence_refs":list(reference.clone(), "One to three references.")
        })), "Up to three exercises."),
        "limitations":list(string.clone(), "Up to five limitations.")
    }))
}

fn request(model: &str, effort: ReasoningEffort, prompt: &str, input: &Value) -> Value {
    json!({
        "model": model,
        "reasoning": {"effort": effort.as_str()},
        "store": false,
        "max_output_tokens": MAX_OUTPUT_TOKENS,
        "instructions": prompt,
        "input": input.to_string(),
        "text": {"format":{
            "type":"json_schema","name":"neondojo_match_assessment","strict":true,
            "schema": report_schema()
        }}
    })
}

fn build_curl_config_for(base_url: &str, secret: &str, body: &str) -> Result<String, &'static str> {
    let mut cfg = String::new();
    if is_anthropic_url(base_url) {
        if !secret.is_empty() {
            let auth = serde_json::to_string(&format!("x-api-key: {secret}"))
                .map_err(|_| "not_configured")?;
            cfg.push_str(&format!("header = {auth}\n"));
        }
        let version = serde_json::to_string(&format!("anthropic-version: {ANTHROPIC_API_VERSION}"))
            .map_err(|_| "not_configured")?;
        cfg.push_str(&format!("header = {version}\n"));
    } else if !secret.is_empty() {
        let auth = serde_json::to_string(&format!("Authorization: Bearer {secret}"))
            .map_err(|_| "not_configured")?;
        cfg.push_str(&format!("header = {auth}\n"));
    }
    let data = serde_json::to_string(body).map_err(|_| "invalid_report")?;
    cfg.push_str(&format!("data-binary = {data}\n"));
    Ok(cfg)
}

fn anthropic_request(
    model: &str,
    effort: Option<ReasoningEffort>,
    system_prompt: &str,
    user_prompt: &str,
    max_tokens: u32,
) -> Value {
    let mut payload = json!({
        "model": model,
        "max_tokens": max_tokens,
        "system": system_prompt,
        "messages": [
            {"role": "user", "content": user_prompt}
        ]
    });
    if anthropic_uses_adaptive_thinking(model) {
        payload["thinking"] = json!({"type": "adaptive", "display": "summarized"});
        if let Some(effort) = effort {
            payload["output_config"] = json!({"effort": effort.as_str()});
        }
    } else {
        payload["temperature"] = json!(CHAT_TEMPERATURE);
    }
    payload
}

#[allow(clippy::too_many_arguments)]
async fn generate(
    secret: &str,
    base_url: &str,
    model: &str,
    effort: Option<ReasoningEffort>,
    compat_effort: Option<ReasoningEffort>,
    thinking_budget: Option<u32>,
    prompt: &str,
    input: &Value,
) -> Result<(Assessment, GenerationTelemetry), &'static str> {
    let responses = base_url == OPENAI_BASE_URL;
    let anthropic = is_anthropic_url(base_url);
    let endpoint = format!(
        "{base_url}/{}",
        if responses {
            "responses"
        } else if anthropic {
            "messages"
        } else {
            "chat/completions"
        }
    );
    let payload = if responses {
        request(model, effort.unwrap_or(ReasoningEffort::Low), prompt, input)
    } else if anthropic {
        let instructions = format!(
            "{}\nReturn one JSON object conforming to this schema, without Markdown fences.\n{}",
            prompt,
            report_schema()
        );
        anthropic_request(
            model,
            Some(effort.unwrap_or(DEFAULT_ANTHROPIC_REASONING_EFFORT)),
            &instructions,
            &input.to_string(),
            MATCH_CHAT_MAX_TOKENS,
        )
    } else {
        chat_request(model, prompt, input, compat_effort, thinking_budget)
    };
    let body = serde_json::to_string(&payload).map_err(|_| "invalid_report")?;
    let config = build_curl_config_for(base_url, secret, &body)?;
    let loopback = is_loopback_url(base_url);
    let started = Instant::now();
    let raw_body = tokio::time::timeout(
        Duration::from_secs(REQUEST_DEADLINE_SECONDS),
        send_raw(config, &endpoint, loopback),
    )
    .await
    .map_err(|_| {
        tracing::warn!("AI assessment exceeded the request deadline");
        "provider"
    })??;
    let latency_ms = started.elapsed().as_millis() as u64;
    if responses {
        let parsed = parse_responses_text(&raw_body, latency_ms)?;
        let report: Assessment =
            serde_json::from_str(&parsed.text).map_err(|_| "invalid_report")?;
        Ok((report, parsed.telemetry))
    } else if anthropic {
        let parsed = parse_anthropic_text(&raw_body, latency_ms)?;
        let cleaned_json = strip_markdown_json_fence(&parsed.text);
        let report: Assessment =
            serde_json::from_str(cleaned_json).map_err(|_| "invalid_report")?;
        Ok((report, parsed.telemetry))
    } else {
        let parsed = parse_chat_text(&raw_body, latency_ms)?;
        let cleaned_json = strip_markdown_json_fence(&parsed.text);
        let report: Assessment =
            serde_json::from_str(cleaned_json).map_err(|_| "invalid_report")?;
        Ok((report, parsed.telemetry))
    }
}

fn chat_text_request(
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    max_tokens: u32,
    compat_effort: Option<ReasoningEffort>,
    thinking_budget: Option<u32>,
) -> Value {
    // Compatible APIs (including local oMLX + Splash + DFlash2 + Qwen4) receive
    // explicit max_tokens and temperature=0.2, omitting per-request thinking fields
    // unless explicitly requested so server-side model_settings.json governs by default.
    let mut payload = json!({
        "model": model,
        "temperature": CHAT_TEMPERATURE,
        "max_tokens": max_tokens,
        "messages": [
            {"role": "system", "content": system_prompt},
            {"role": "user", "content": user_prompt}
        ]
    });
    if let Some(effort) = compat_effort {
        payload["reasoning_effort"] = json!(effort.as_str());
        payload["chat_template_kwargs"] = json!({"reasoning_effort": effort.as_str()});
    }
    if let Some(budget) = thinking_budget {
        payload["thinking_budget"] = json!(budget);
        payload["enable_thinking"] = json!(budget > 0);
    }
    payload
}

fn chat_request(
    model: &str,
    prompt: &str,
    input: &Value,
    compat_effort: Option<ReasoningEffort>,
    thinking_budget: Option<u32>,
) -> Value {
    let instructions = format!(
        "{}\nReturn one JSON object conforming to this schema, without Markdown fences.\n{}",
        prompt,
        report_schema()
    );
    chat_text_request(
        model,
        &instructions,
        &input.to_string(),
        MATCH_CHAT_MAX_TOKENS,
        compat_effort,
        thinking_budget,
    )
}

/// Separate `<think>...</think>` blocks and optional `reasoning_content` from
/// final visible prose/JSON.
pub fn extract_think_tags(
    content: &str,
    existing_reasoning: Option<&str>,
) -> (String, Option<String>) {
    let mut thinking_parts: Vec<String> = Vec::new();
    if let Some(existing) = existing_reasoning
        && !existing.trim().is_empty()
    {
        thinking_parts.push(existing.trim().to_owned());
    }

    let mut visible = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(start) = find_ascii_ci(rest, "<think>") {
        visible.push_str(&rest[..start]);
        let after_open = &rest[start + "<think>".len()..];
        if let Some(end) = find_ascii_ci(after_open, "</think>") {
            let inner = after_open[..end].trim();
            if !inner.is_empty() {
                thinking_parts.push(inner.to_owned());
            }
            rest = &after_open[end + "</think>".len()..];
        } else {
            // Unclosed thinking trace (e.g. model hit max_tokens inside <think>).
            let inner = after_open.trim();
            if !inner.is_empty() {
                thinking_parts.push(inner.to_owned());
            }
            rest = "";
            break;
        }
    }
    visible.push_str(rest);

    let thinking = if thinking_parts.is_empty() {
        None
    } else {
        Some(thinking_parts.join("\n\n"))
    };
    (visible.trim().to_owned(), thinking)
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    h.windows(n.len()).position(|w| w.eq_ignore_ascii_case(n))
}

fn strip_markdown_json_fence(text: &str) -> &str {
    let trimmed = text.trim();
    let Some(after_open) = trimmed.strip_prefix("```") else {
        return trimmed;
    };
    let after_lang = after_open
        .find('\n')
        .map_or(after_open, |idx| &after_open[idx + 1..]);
    after_lang
        .trim_end()
        .strip_suffix("```")
        .map_or(trimmed, str::trim)
}

fn parse_chat_text(body: &[u8], latency_ms: u64) -> Result<TextCompletion, &'static str> {
    let reply: Value = serde_json::from_slice(body).map_err(|_| "provider")?;
    let choice = &reply["choices"][0];
    if choice["finish_reason"] != "stop" || !choice["message"]["refusal"].is_null() {
        return Err("provider");
    }
    let raw_content = choice["message"]["content"]
        .as_str()
        .ok_or("invalid_report")?;
    let reasoning_field = choice["message"]["reasoning_content"]
        .as_str()
        .or_else(|| choice["message"]["reasoning"].as_str());
    let (visible, thinking_trace) = extract_think_tags(raw_content, reasoning_field);

    let usage = &reply["usage"];
    let input_tokens = usage["prompt_tokens"].as_u64().unwrap_or(0);
    let output_tokens = usage["completion_tokens"].as_u64().unwrap_or(0);
    let thinking_tokens = usage["completion_tokens_details"]["reasoning_tokens"]
        .as_u64()
        .or_else(|| usage["reasoning_tokens"].as_u64())
        .unwrap_or(0);
    let tokens_per_sec = usage["generation_tokens_per_second"]
        .as_f64()
        .filter(|v| v.is_finite() && *v > 0.0)
        .or_else(|| {
            let dur = usage["generation_duration"].as_f64()?;
            (dur > 0.0 && output_tokens > 0).then(|| output_tokens as f64 / dur)
        })
        .unwrap_or_else(|| {
            if latency_ms > 0 && output_tokens > 0 {
                (output_tokens as f64) / (latency_ms as f64 / 1000.0)
            } else {
                0.0
            }
        });

    Ok(TextCompletion {
        text: visible,
        telemetry: GenerationTelemetry {
            thinking_trace,
            latency_ms,
            tokens_per_sec: (tokens_per_sec * 10.0).round() / 10.0,
            input_tokens,
            output_tokens,
            thinking_tokens,
        },
    })
}

fn parse_anthropic_text(body: &[u8], latency_ms: u64) -> Result<TextCompletion, &'static str> {
    let reply: Value = serde_json::from_slice(body).map_err(|_| "provider")?;
    // Requests carry no tools or stop sequences, so only `end_turn` marks a
    // complete reply. Others, such as `max_tokens`, leave partial text.
    match reply["stop_reason"].as_str() {
        Some("end_turn") => {}
        Some("max_tokens" | "model_context_window_exceeded") => {
            tracing::warn!("Anthropic assessment was cut off by a token limit");
            return Err("provider");
        }
        _ => {
            tracing::warn!("Anthropic assessment response did not complete");
            return Err("provider");
        }
    }
    let blocks = reply["content"].as_array().ok_or("invalid_report")?;
    let mut text_parts: Vec<&str> = Vec::new();
    let mut think_parts: Vec<&str> = Vec::new();
    for block in blocks {
        match block["type"].as_str() {
            Some("text") => {
                if let Some(t) = block["text"].as_str() {
                    text_parts.push(t);
                }
            }
            Some("thinking") => {
                if let Some(t) = block["thinking"].as_str() {
                    think_parts.push(t);
                }
            }
            _ => {}
        }
    }
    let joined_text = text_parts.join("\n");
    let joined_think = if think_parts.is_empty() {
        None
    } else {
        Some(think_parts.join("\n"))
    };
    let (visible, thinking_trace) = extract_think_tags(&joined_text, joined_think.as_deref());
    let usage = &reply["usage"];
    let input_tokens = usage["input_tokens"].as_u64().unwrap_or(0);
    let output_tokens = usage["output_tokens"].as_u64().unwrap_or(0);
    let tokens_per_sec = if latency_ms > 0 && output_tokens > 0 {
        ((output_tokens as f64) / (latency_ms as f64 / 1000.0) * 10.0).round() / 10.0
    } else {
        0.0
    };
    Ok(TextCompletion {
        text: visible,
        telemetry: GenerationTelemetry {
            thinking_trace,
            latency_ms,
            tokens_per_sec,
            input_tokens,
            output_tokens,
            thinking_tokens: 0,
        },
    })
}

async fn send_raw(config: String, endpoint: &str, loopback: bool) -> Result<Vec<u8>, &'static str> {
    let mut cmd = tokio::process::Command::new("/usr/bin/curl");
    cmd.arg("-q")
        .arg("--max-time")
        .arg(TRANSFER_SECONDS.to_string())
        .args([
            "--silent",
            "--fail-with-body",
            "--proto",
            if loopback { "=http,https" } else { "=https" },
            "--connect-timeout",
            "10",
            "--max-filesize",
            "262144",
            "--header",
            "Content-Type: application/json",
            "--config",
            "-",
            "--write-out",
            "\n%{http_code}",
            "--globoff",
        ]);
    if loopback {
        cmd.args(["--noproxy", "*"]);
    }
    let mut child = cmd
        .args(["--url", endpoint])
        .env_remove("OPENAI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OMLX_API_KEY")
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(curl_io_failure)?;
    let mut stdin = child.stdin.take().ok_or("provider")?;
    stdin
        .write_all(config.as_bytes())
        .await
        .map_err(curl_io_failure)?;
    drop(stdin);
    let mut raw = Vec::new();
    let output_limit = MAX_RESPONSE_BYTES + HTTP_STATUS_BYTES;
    child
        .stdout
        .take()
        .ok_or("provider")?
        .take((output_limit + 1) as u64)
        .read_to_end(&mut raw)
        .await
        .map_err(curl_io_failure)?;
    if raw.len() > output_limit {
        tracing::warn!("AI assessment response exceeded the size limit");
        return Err("provider");
    }
    let exit = child.wait().await.map_err(curl_io_failure)?;
    let (body, status) = split_http_status(&raw).unwrap_or((&[], 0));
    if !exit.success() || !(200..300).contains(&status) {
        tracing::warn!(
            http_status = status,
            curl_exit = ?exit.code(),
            provider_code = provider_error_code(body),
            "AI assessment request failed"
        );
        return Err("provider");
    }
    Ok(body.to_vec())
}

fn curl_io_failure(error: std::io::Error) -> &'static str {
    tracing::warn!(kind = ?error.kind(), "AI assessment transport I/O failed");
    "provider"
}

fn split_http_status(raw: &[u8]) -> Option<(&[u8], u16)> {
    let (body, [separator, digits @ ..]) = raw.split_last_chunk::<HTTP_STATUS_BYTES>()?;
    if *separator != b'\n' || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some((body, std::str::from_utf8(digits).ok()?.parse().ok()?))
}

fn provider_error_code(body: &[u8]) -> &'static str {
    let Ok(error) = serde_json::from_slice::<Value>(body) else {
        return "unknown";
    };
    match error["error"]["code"].as_str() {
        Some("insufficient_quota") => "insufficient_quota",
        Some("invalid_api_key") => "invalid_api_key",
        Some("model_not_found") => "model_not_found",
        Some("rate_limit_exceeded") => "rate_limit_exceeded",
        Some("context_length_exceeded") => "context_length_exceeded",
        _ => "unknown",
    }
}

#[derive(Deserialize)]
struct Response {
    status: String,
    output: Vec<Output>,
    #[serde(default)]
    usage: Option<Value>,
}

#[derive(Deserialize)]
struct Output {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    content: Vec<Content>,
}

#[derive(Deserialize)]
struct Content {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

fn parse_responses_text(raw: &[u8], latency_ms: u64) -> Result<TextCompletion, &'static str> {
    let parsed: Response = serde_json::from_slice(raw).map_err(|_| {
        tracing::warn!("OpenAI assessment returned an invalid Responses envelope");
        "provider"
    })?;
    match parsed.status.as_str() {
        "completed" => {}
        "incomplete" => {
            tracing::warn!("OpenAI assessment returned an incomplete response");
            return Err("provider");
        }
        _ => {
            tracing::warn!("OpenAI assessment response did not complete");
            return Err("provider");
        }
    }
    let mut contents = parsed
        .output
        .into_iter()
        .filter(|item| item.kind == "message")
        .flat_map(|item| item.content);
    let output = contents.next().ok_or("invalid_report")?;
    if output.kind != "output_text" || contents.next().is_some() {
        return Err("invalid_report");
    }
    let text = output.text.ok_or("invalid_report")?;
    let usage = parsed.usage.unwrap_or(Value::Null);
    let input_tokens = usage["input_tokens"].as_u64().unwrap_or(0);
    let output_tokens = usage["output_tokens"].as_u64().unwrap_or(0);
    let thinking_tokens = usage["output_tokens_details"]["reasoning_tokens"]
        .as_u64()
        .unwrap_or(0);
    let tokens_per_sec = if latency_ms > 0 && output_tokens > 0 {
        ((output_tokens as f64) / (latency_ms as f64 / 1000.0) * 10.0).round() / 10.0
    } else {
        0.0
    };
    Ok(TextCompletion {
        text,
        telemetry: GenerationTelemetry {
            thinking_trace: None,
            latency_ms,
            tokens_per_sec,
            input_tokens,
            output_tokens,
            thinking_tokens,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(omlx.provider_kind(), "omlx");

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

        // Explicit ANTHROPIC_API_KEY without OMLX_* uses Claude Sonnet 5.5 (effort: medium)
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
        assert_eq!(anthropic.provider_kind(), "anthropic");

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
        assert_eq!(anthropic.provider_kind(), "anthropic");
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

        let default_payload = chat_text_request(DEFAULT_MODEL, "sys", "usr", 4096, None, None);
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

        let override_payload = chat_text_request(
            DEFAULT_MODEL,
            "sys",
            "usr",
            8192,
            high_omlx.reasoning_effort(),
            high_omlx.thinking_budget(),
        );
        assert_eq!(override_payload["reasoning_effort"], "high");
        assert_eq!(
            override_payload["chat_template_kwargs"]["reasoning_effort"],
            "high"
        );
        assert_eq!(override_payload["thinking_budget"], 6144);
        assert_eq!(override_payload["enable_thinking"], true);

        let disabled_thinking = chat_text_request(DEFAULT_MODEL, "sys", "usr", 4096, None, Some(0));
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
    fn anthropic_request_uses_adaptive_thinking_for_claude_5_and_legacy_temperature_for_claude_4() {
        assert!(anthropic_uses_adaptive_thinking("claude-sonnet-5-5"));
        assert!(anthropic_uses_adaptive_thinking("claude-opus-5-5"));
        assert!(anthropic_uses_adaptive_thinking("claude-sonnet-4-7"));
        assert!(!anthropic_uses_adaptive_thinking(
            "claude-sonnet-4-20250514"
        ));
        assert!(!anthropic_uses_adaptive_thinking(
            "claude-3-7-sonnet-20250219"
        ));

        let v5 = anthropic_request(
            DEFAULT_ANTHROPIC_MODEL,
            Some(ReasoningEffort::Medium),
            "sys",
            "usr",
            4096,
        );
        assert_eq!(v5["thinking"]["type"], "adaptive");
        assert_eq!(v5["output_config"]["effort"], "medium");
        assert!(v5.get("temperature").is_none());

        let v4 = anthropic_request(
            "claude-sonnet-4-20250514",
            Some(ReasoningEffort::Medium),
            "sys",
            "usr",
            4096,
        );
        assert!(v4.get("thinking").is_none());
        assert_eq!(v4["temperature"], json!(CHAT_TEMPERATURE));

        let cfg = build_curl_config_for(ANTHROPIC_BASE_URL, "sk-ant-secret", "{}").unwrap();
        assert!(cfg.contains("x-api-key: sk-ant-secret"));
        assert!(cfg.contains("anthropic-version: 2023-06-01"));
        assert!(!cfg.contains("Authorization: Bearer"));

        let parsed = parse_anthropic_text(
            br#"{"stop_reason":"end_turn","content":[{"type":"thinking","thinking":"Checking shots"},{"type":"text","text":"Play 16/10 10/6."}],"usage":{"input_tokens":1200,"output_tokens":450}}"#,
            3000,
        )
        .unwrap();
        assert_eq!(parsed.text, "Play 16/10 10/6.");
        assert_eq!(
            parsed.telemetry.thinking_trace.as_deref(),
            Some("Checking shots")
        );
        assert_eq!(parsed.telemetry.input_tokens, 1200);
        assert_eq!(parsed.telemetry.output_tokens, 450);
        assert_eq!(parsed.telemetry.tokens_per_sec, 150.0);

        for stop_reason in [
            json!("max_tokens"),
            json!("model_context_window_exceeded"),
            json!("refusal"),
            Value::Null,
        ] {
            let reply = json!({
                "stop_reason": stop_reason,
                "content": [{"type": "text", "text": "Play 16/10 and then"}]
            });
            assert_eq!(
                parse_anthropic_text(&serde_json::to_vec(&reply).unwrap(), 100).unwrap_err(),
                "provider",
                "{stop_reason} is not a complete reply"
            );
        }
    }

    #[test]
    fn only_a_plausible_key_counts_as_configured_for_remote_while_loopback_allows_empty() {
        assert!(AssessmentProvider::with_key("sk-test_1").configured());
        for key in ["", "two words", "line\nbreak", "quote\"", "schlüssel"] {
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
    fn compatible_chat_extracts_think_tags_fences_and_telemetry() {
        let input = json!({"output_language":"de"});
        let prompt = "Eigene Anweisung\nExplain {cube} decisions.";
        let responses = request("model", ReasoningEffort::Low, prompt, &input);
        let chat = chat_request("model", prompt, &input, None, None);
        assert_eq!(responses["instructions"], prompt);
        assert_eq!(responses["input"], input.to_string());
        assert_eq!(chat["max_tokens"], MATCH_CHAT_MAX_TOKENS);
        assert_eq!(chat["temperature"], CHAT_TEMPERATURE);
        assert!(chat.get("chat_template_kwargs").is_none());
        assert!(
            chat["messages"][0]["content"]
                .as_str()
                .unwrap()
                .starts_with(prompt)
        );
        assert!(
            chat["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains(&responses["text"]["format"]["schema"].to_string())
        );
        assert_eq!(chat["messages"][1]["content"], input.to_string());

        let report = json!({"summary":"Summary","next_match_focus":"Focus","topics":[],"key_decisions":[],"training":[],"limitations":[]});
        let wrapped = format!("<think>checking pips</think>\n```json\n{report}\n```");
        let mut reply = json!({
            "choices":[{"finish_reason":"stop","message":{"content": wrapped, "reasoning_content": "server reasoning"}}],
            "usage":{"prompt_tokens": 500, "completion_tokens": 220, "reasoning_tokens": 120, "generation_tokens_per_second": 142.4}
        });
        let parsed = parse_chat_text(&serde_json::to_vec(&reply).unwrap(), 1500).unwrap();
        assert_eq!(
            parsed.telemetry.thinking_trace.as_deref(),
            Some("server reasoning\n\nchecking pips")
        );
        assert_eq!(parsed.telemetry.input_tokens, 500);
        assert_eq!(parsed.telemetry.output_tokens, 220);
        assert_eq!(parsed.telemetry.thinking_tokens, 120);
        assert_eq!(parsed.telemetry.tokens_per_sec, 142.4);
        let decoded: Assessment =
            serde_json::from_str(strip_markdown_json_fence(&parsed.text)).unwrap();
        assert_eq!(decoded.summary, "Summary");

        reply["choices"][0]["finish_reason"] = json!("length");
        assert!(parse_chat_text(&serde_json::to_vec(&reply).unwrap(), 100).is_err());
    }

    #[test]
    fn separates_curl_status_from_the_response_body() {
        let body = br#"{"status":"completed","output":[]}"#;
        let mut output = body.to_vec();
        output.extend_from_slice(b"\n200");
        assert_eq!(split_http_status(&output), Some((body.as_slice(), 200)));
        assert_eq!(split_http_status(b"\n000"), Some((b"".as_slice(), 0)));
        assert_eq!(split_http_status(body), None);
    }

    #[test]
    fn provider_error_codes_omit_untrusted_text() {
        assert_eq!(
            provider_error_code(br#"{"error":{"code":"insufficient_quota","message":"private"}}"#),
            "insufficient_quota"
        );
        assert_eq!(
            provider_error_code(br#"{"error":{"code":"arbitrary upstream text"}}"#),
            "unknown"
        );
    }

    #[test]
    fn requests_a_strict_schema_with_all_ten_topics_and_ignores_reasoning_items() {
        let request = request(
            DEFAULT_OPENAI_MODEL,
            DEFAULT_REASONING_EFFORT,
            "Assess the target player.",
            &json!({"target_player":"white"}),
        );
        assert_eq!(request["model"], "gpt-6.2-sol");
        assert_eq!(request["reasoning"]["effort"], "high");
        assert_eq!(request["max_output_tokens"], MAX_OUTPUT_TOKENS);
        let topic = &request["text"]["format"]["schema"]["properties"]["topics"]["items"]["properties"]
            ["topic"];
        assert_eq!(topic["type"], "string");
        assert_eq!(topic["enum"].as_array().unwrap().len(), 10);
        let report = json!({"summary":"Summary","next_match_focus":"Focus",
            "topics":[],"key_decisions":[],"training":[],"limitations":[]});
        let response = json!({"status":"completed","output":[{"type":"reasoning"},
            {"type":"message","content":[{"type":"output_text","text":report.to_string()}]}]});
        let parsed = parse_responses_text(&serde_json::to_vec(&response).unwrap(), 500).unwrap();
        let decoded: Assessment = serde_json::from_str(&parsed.text).unwrap();
        assert_eq!(decoded.summary, "Summary");
        assert!(parse_responses_text(br#"{"status":"incomplete","output":[]}"#, 100).is_err());
        assert!(
            parse_responses_text(
                br#"{"status":"completed","output":[{"type":"message","content":[{"type":"refusal"}]}]}"#,
                100
            )
            .is_err()
        );
    }
}
