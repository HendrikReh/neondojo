//! The browser never receives the API key or the upstream response body.
use super::{Assessment, TopicName};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{process::Stdio, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_MODEL: &str = "gpt-6.2-sol";
pub const DEFAULT_REASONING_EFFORT: ReasoningEffort = ReasoningEffort::High;
/// Reasoning tokens count toward this limit. With gpt-6.2-sol on a 24-decision
/// payload, reports used about 3,100 (high), 6,400 (xhigh) and 14,200 (max).
const MAX_OUTPUT_TOKENS: u32 = 40_000;
/// curl's transfer limit. The same reports took about 80 s (high), 145 s
/// (xhigh) and 306 s (max).
const TRANSFER_SECONDS: u64 = 600;
/// The overall request deadline, which must end before the job lease expires.
pub(super) const REQUEST_DEADLINE_SECONDS: u64 = TRANSFER_SECONDS + 5;
const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const HTTP_STATUS_BYTES: usize = 4;

/// Reasoning effort for the OpenAI Responses API. Compatible Chat Completions
/// providers receive no reasoning setting.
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

    pub(super) fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|effort| effort.as_str().eq_ignore_ascii_case(value.trim()))
    }
}

/// An immutable assessment destination and the credential associated with it.
/// The key has no `Debug` output, so it cannot reach a log.
#[derive(Clone)]
pub struct AssessmentProvider {
    base_url: String,
    key: Option<String>,
    model: String,
    reasoning_effort: ReasoningEffort,
}

impl AssessmentProvider {
    /// Validates the complete credential before it is stored or used for requests.
    pub fn from_settings(
        base_url: &str,
        model: &str,
        reasoning_effort: ReasoningEffort,
        key: String,
    ) -> Option<Self> {
        let base = url::Url::parse(base_url.trim()).ok()?;
        if base.scheme() != "https"
            || base.host_str().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || model.trim().is_empty()
            || model.len() > 256
            || model.chars().any(char::is_control)
            || key.is_empty()
            || key.len() > 8192
            || !key.bytes().all(|c| c.is_ascii_graphic())
        {
            return None;
        }
        Some(Self {
            base_url: base.as_str().trim_end_matches('/').to_owned(),
            model: model.trim().into(),
            key: Some(key),
            reasoning_effort,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn unavailable() -> Self {
        Self::new(None, None, None)
    }

    pub(crate) fn from_env_layers<B: AsRef<[u8]>>(dotenvs: &[B]) -> Self {
        Self::from_env_values_layers(
            std::env::var("OPENAI_API_KEY").ok(),
            std::env::var("NEONDOJO_ASSESSMENT_MODEL").ok(),
            std::env::var("NEONDOJO_ASSESSMENT_REASONING_EFFORT").ok(),
            dotenvs,
        )
    }

    #[cfg(test)]
    fn from_env_values(key: Option<String>, model: Option<String>, dotenv: &[u8]) -> Self {
        Self::from_env_values_layers(key, model, None, &[dotenv])
    }

    /// Process values win over dotenv layers; an unknown effort counts as unset.
    fn from_env_values_layers<B: AsRef<[u8]>>(
        key: Option<String>,
        model: Option<String>,
        effort: Option<String>,
        dotenvs: &[B],
    ) -> Self {
        let mut key = key.filter(|value| !value.trim().is_empty());
        let mut model = model.filter(|value| !value.trim().is_empty());
        let mut effort = effort.as_deref().and_then(ReasoningEffort::parse);
        for dotenv in dotenvs {
            for (name, value) in dotenvy::from_read_iter(dotenv.as_ref()).flatten() {
                if value.trim().is_empty() {
                    continue;
                }
                match name.as_str() {
                    "OPENAI_API_KEY" if key.is_none() => key = Some(value),
                    "NEONDOJO_ASSESSMENT_MODEL" if model.is_none() => model = Some(value),
                    "NEONDOJO_ASSESSMENT_REASONING_EFFORT" if effort.is_none() => {
                        effort = ReasoningEffort::parse(&value);
                    }
                    _ => {}
                }
            }
        }
        Self::new(key, model, effort)
    }

    fn new(key: Option<String>, model: Option<String>, effort: Option<ReasoningEffort>) -> Self {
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
                .unwrap_or_else(|| DEFAULT_MODEL.into()),
            reasoning_effort: effort.unwrap_or(DEFAULT_REASONING_EFFORT),
        }
    }

    pub(crate) fn with_key(key: &str) -> Self {
        Self::new(Some(key.into()), None, None)
    }

    pub fn configured(&self) -> bool {
        self.key.is_some()
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    /// The configured effort, kept for every provider so Settings can show it.
    pub fn configured_reasoning_effort(&self) -> ReasoningEffort {
        self.reasoning_effort
    }

    /// The effort a new job records and sends. Only the OpenAI Responses API uses one.
    pub fn reasoning_effort(&self) -> Option<ReasoningEffort> {
        (self.base_url == OPENAI_BASE_URL).then_some(self.reasoning_effort)
    }

    pub(super) async fn generate(
        &self,
        model: &str,
        effort: Option<ReasoningEffort>,
        prompt: &str,
        input: &Value,
    ) -> Result<Assessment, &'static str> {
        let secret = self.key.as_deref().ok_or("not_configured")?;
        generate(secret, &self.base_url, model, effort, prompt, input).await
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
    // Describe the constraints enforced by evidence::validate even when the
    // user writes just a few words. Keep the schema usable by fine-tuned models.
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

async fn generate(
    secret: &str,
    base_url: &str,
    model: &str,
    effort: Option<ReasoningEffort>,
    prompt: &str,
    input: &Value,
) -> Result<Assessment, &'static str> {
    let responses = base_url == OPENAI_BASE_URL;
    let endpoint = format!(
        "{base_url}/{}",
        if responses {
            "responses"
        } else {
            "chat/completions"
        }
    );
    let payload = if responses {
        // Every OpenAI job records its effort; migration 0108 backfilled `low`.
        request(model, effort.unwrap_or(ReasoningEffort::Low), prompt, input)
    } else {
        chat_request(model, prompt, input)
    };
    let body = serde_json::to_string(&payload).map_err(|_| "invalid_report")?;
    // Pass the header and body via stdin, away from process arguments and logs.
    // Ignore curlrc, enforce TLS, and do not follow redirects to other hosts.
    let config = format!(
        "header = {}\ndata-binary = {}\n",
        serde_json::to_string(&format!("Authorization: Bearer {secret}"))
            .map_err(|_| "not_configured")?,
        serde_json::to_string(&body).map_err(|_| "invalid_report")?
    );
    tokio::time::timeout(
        Duration::from_secs(REQUEST_DEADLINE_SECONDS),
        send(config, &endpoint, responses),
    )
    .await
    .map_err(|_| {
        tracing::warn!("AI assessment exceeded the request deadline");
        "provider"
    })?
}

fn chat_request(model: &str, prompt: &str, input: &Value) -> Value {
    // Some compatible APIs support Chat Completions without the response_format extension.
    // All providers still pass through the same typed decoder and evidence validation.
    let instructions = format!(
        "{}\nReturn one JSON object conforming to this schema, without Markdown fences.\n{}",
        prompt,
        report_schema()
    );
    json!({
        "model": model,
        "messages": [
            {"role":"system","content":instructions},
            {"role":"user","content":input.to_string()}
        ]
    })
}

fn parse_chat(body: &[u8]) -> Result<Assessment, &'static str> {
    let reply: Value = serde_json::from_slice(body).map_err(|_| "provider")?;
    let choice = &reply["choices"][0];
    if choice["finish_reason"] != "stop" || !choice["message"]["refusal"].is_null() {
        return Err("provider");
    }
    serde_json::from_str(
        choice["message"]["content"]
            .as_str()
            .ok_or("invalid_report")?,
    )
    .map_err(|_| "invalid_report")
}

async fn send(config: String, endpoint: &str, responses: bool) -> Result<Assessment, &'static str> {
    let mut child = tokio::process::Command::new("/usr/bin/curl")
        .arg("-q")
        .arg("--max-time")
        .arg(TRANSFER_SECONDS.to_string())
        .args([
            "--silent",
            "--fail-with-body",
            "--proto",
            "=https",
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
            "--url",
            endpoint,
        ])
        .env_remove("OPENAI_API_KEY")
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
    if responses {
        parse(body)
    } else {
        parse_chat(body)
    }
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

fn parse(raw: &[u8]) -> Result<Assessment, &'static str> {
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
    serde_json::from_str(output.text.as_deref().ok_or("invalid_report")?)
        .map_err(|_| "invalid_report")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_dotenv_configures_assessments_and_respects_exported_settings() {
        let dotenv = b"export OPENAI_API_KEY='sk-test-file' # assessment\nNEONDOJO_ASSESSMENT_MODEL=file-model\n";
        let file = AssessmentProvider::from_env_values(None, None, dotenv);
        assert!(file.configured());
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

        // Empty or whitespace-only process env vars must fall back to dotenv layers.
        let fallback = AssessmentProvider::from_env_values_layers(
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
    fn only_openai_jobs_record_a_reasoning_effort() {
        let openai = AssessmentProvider::from_settings(
            OPENAI_BASE_URL,
            "model",
            ReasoningEffort::Max,
            "token".into(),
        )
        .unwrap();
        assert_eq!(openai.reasoning_effort(), Some(ReasoningEffort::Max));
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
    fn only_a_plausible_key_counts_as_configured() {
        assert!(AssessmentProvider::with_key("sk-test_1").configured());
        for key in ["", "two words", "line\nbreak", "quote\"", "schlüssel"] {
            assert!(!AssessmentProvider::with_key(key).configured(), "{key:?}");
        }
        assert!(!AssessmentProvider::new(None, None, None).configured());
        assert_eq!(
            AssessmentProvider::new(None, Some(" ".into()), None).model(),
            DEFAULT_MODEL
        );
        assert_eq!(
            AssessmentProvider::new(None, Some("other".into()), None).model(),
            "other"
        );
    }

    #[test]
    fn saved_provider_binds_a_key_to_a_valid_https_base() {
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
                .is_none()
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
    fn compatible_chat_assessment_uses_the_report_schema_and_checks_completion() {
        let input = json!({"output_language":"de"});
        let prompt = "Eigene Anweisung\nExplain {cube} decisions.";
        let responses = request("model", ReasoningEffort::Low, prompt, &input);
        let chat = chat_request("model", prompt, &input);
        assert_eq!(responses["instructions"], prompt);
        assert_eq!(responses["input"], input.to_string());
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
        let mut reply =
            json!({"choices":[{"finish_reason":"stop","message":{"content":report.to_string()}}]});
        assert_eq!(
            parse_chat(&serde_json::to_vec(&reply).unwrap())
                .unwrap()
                .summary,
            "Summary"
        );
        reply["choices"][0]["finish_reason"] = json!("length");
        assert!(parse_chat(&serde_json::to_vec(&reply).unwrap()).is_err());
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
            DEFAULT_MODEL,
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
        assert_eq!(
            parse(&serde_json::to_vec(&response).unwrap())
                .unwrap()
                .summary,
            "Summary"
        );
        assert!(parse(br#"{"status":"incomplete","output":[]}"#).is_err());
        assert!(parse(br#"{"status":"completed","output":[{"type":"message","content":[{"type":"refusal"}]}]}"#).is_err());
    }
}
