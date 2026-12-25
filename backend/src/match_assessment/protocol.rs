//! What the supported AI APIs expect in a request and return in a reply.
use super::{ReasoningEffort, TopicName};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const ANTHROPIC_API_VERSION: &str = "2023-06-01";
const CHAT_TEMPERATURE: f64 = 0.2;

/// Which service an AI provider's address belongs to. It decides the API.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderKind {
    /// A local server, normally oMLX, with the Chat Completions API.
    Omlx,
    /// Anthropic's Messages API.
    Anthropic,
    /// OpenAI's Responses API.
    OpenAi,
    /// Another remote service with the Chat Completions API.
    OpenAiCompatible,
}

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

/// One prompt for any of the APIs.
pub(super) struct Request<'a> {
    pub(super) model: &'a str,
    /// For the OpenAI and Anthropic APIs.
    pub(super) effort: ReasoningEffort,
    /// Overrides for Chat Completions. By default the server's own settings,
    /// such as oMLX's `model_settings.json`, govern thinking.
    pub(super) compat_effort: Option<ReasoningEffort>,
    pub(super) thinking_budget: Option<u32>,
    pub(super) system: &'a str,
    pub(super) user: &'a str,
    pub(super) max_tokens: u32,
    /// The schema of a JSON reply. Without one the reply is prose.
    pub(super) schema: Option<Value>,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Omlx => "omlx",
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::OpenAiCompatible => "openai_compatible",
        }
    }

    /// Whether requests always name a reasoning effort.
    pub(super) fn takes_effort(self) -> bool {
        matches!(self, Self::Anthropic | Self::OpenAi)
    }

    /// The name of the API in error messages.
    pub(super) fn api_name(self) -> &'static str {
        match self {
            Self::OpenAi => "Responses",
            Self::Anthropic => "Anthropic",
            Self::Omlx | Self::OpenAiCompatible => "Chat Completions",
        }
    }

    pub(super) fn path(self) -> &'static str {
        match self {
            Self::OpenAi => "responses",
            Self::Anthropic => "messages",
            Self::Omlx | Self::OpenAiCompatible => "chat/completions",
        }
    }

    /// The headers that carry the key `secret`, which is empty for a local
    /// server without one.
    pub(super) fn headers(self, secret: &str) -> Vec<String> {
        let mut headers = Vec::new();
        if self == Self::Anthropic {
            if !secret.is_empty() {
                headers.push(format!("x-api-key: {secret}"));
            }
            headers.push(format!("anthropic-version: {ANTHROPIC_API_VERSION}"));
        } else if !secret.is_empty() {
            headers.push(format!("Authorization: Bearer {secret}"));
        }
        headers
    }

    pub(super) fn body(self, request: &Request<'_>) -> Value {
        match self {
            Self::OpenAi => responses_body(request),
            Self::Anthropic => anthropic_body(request),
            Self::Omlx => {
                let mut body = chat_body(request);
                if let Some(schema) = &request.schema {
                    body["response_format"] =
                        json!({"type": "json_schema", "json_schema": report_format(schema)});
                }
                body
            }
            // Some of these servers refuse a request that names a schema.
            Self::OpenAiCompatible => chat_body(request),
        }
    }

    /// The reply in `raw`, or a code for why it is unusable.
    pub(super) fn parse(self, raw: &[u8], latency_ms: u64) -> Result<TextCompletion, &'static str> {
        match self {
            Self::OpenAi => parse_responses_text(raw, latency_ms),
            Self::Anthropic => parse_anthropic_text(raw, latency_ms),
            Self::Omlx | Self::OpenAiCompatible => parse_chat_text(raw, latency_ms),
        }
    }
}

/// True for Claude 4.7+ and 5.x models (and fable/mythos): these reject `temperature`
/// and take adaptive thinking + `output_config.effort` instead.
fn anthropic_uses_adaptive_thinking(model: &str) -> bool {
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

fn responses_body(request: &Request<'_>) -> Value {
    let mut body = json!({
        "model": request.model,
        "reasoning": {"effort": request.effort.as_str()},
        "store": false,
        "max_output_tokens": request.max_tokens,
        "instructions": request.system,
        "input": request.user,
    });
    if let Some(schema) = &request.schema {
        let mut format = report_format(schema);
        format["type"] = json!("json_schema");
        body["text"] = json!({ "format": format });
    }
    body
}

/// A schema that the server holds the model to while it writes.
fn report_format(schema: &Value) -> Value {
    json!({"name": "neondojo_match_assessment", "strict": true, "schema": schema})
}

/// The system prompt with the schema, for APIs whose requests here enforce none,
/// and for local servers, which may not enforce it for every model.
fn system_with_schema(request: &Request<'_>) -> String {
    match &request.schema {
        Some(schema) => format!(
            "{}\nReturn one JSON object conforming to this schema, without Markdown fences.\n{schema}",
            request.system
        ),
        None => request.system.to_owned(),
    }
}

fn anthropic_body(request: &Request<'_>) -> Value {
    let mut body = json!({
        "model": request.model,
        "max_tokens": request.max_tokens,
        "system": system_with_schema(request),
        "messages": [
            {"role": "user", "content": request.user}
        ]
    });
    if anthropic_uses_adaptive_thinking(request.model) {
        body["thinking"] = json!({"type": "adaptive", "display": "summarized"});
        body["output_config"] = json!({"effort": request.effort.as_str()});
    } else {
        body["temperature"] = json!(CHAT_TEMPERATURE);
    }
    body
}

fn chat_body(request: &Request<'_>) -> Value {
    let mut body = json!({
        "model": request.model,
        "temperature": CHAT_TEMPERATURE,
        "max_tokens": request.max_tokens,
        "messages": [
            {"role": "system", "content": system_with_schema(request)},
            {"role": "user", "content": request.user}
        ]
    });
    if let Some(effort) = request.compat_effort {
        body["reasoning_effort"] = json!(effort.as_str());
        body["chat_template_kwargs"] = json!({"reasoning_effort": effort.as_str()});
    }
    if let Some(budget) = request.thinking_budget {
        body["thinking_budget"] = json!(budget);
        body["enable_thinking"] = json!(budget > 0);
    }
    body
}

/// The schema of an [`Assessment`](super::Assessment).
pub(super) fn report_schema() -> Value {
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
            "evidence_refs":list(reference, "One to three references.")
        })), "Up to three exercises."),
        "limitations":list(string, "Up to five limitations.")
    }))
}

/// Output tokens per second of the whole request, for APIs that do not
/// measure generation themselves.
fn tokens_per_sec(output_tokens: u64, latency_ms: u64) -> f64 {
    if latency_ms == 0 {
        return 0.0;
    }
    output_tokens as f64 / (latency_ms as f64 / 1000.0)
}

fn tenths(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// Separate `<think>...</think>` blocks and optional `reasoning_content` from
/// final visible prose/JSON.
fn extract_think_tags(content: &str, existing_reasoning: Option<&str>) -> (String, Option<String>) {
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
    let measured = usage["generation_tokens_per_second"]
        .as_f64()
        .filter(|v| v.is_finite() && *v > 0.0)
        .or_else(|| {
            let dur = usage["generation_duration"].as_f64()?;
            (dur > 0.0 && output_tokens > 0).then(|| output_tokens as f64 / dur)
        })
        .unwrap_or_else(|| tokens_per_sec(output_tokens, latency_ms));

    Ok(TextCompletion {
        text: visible,
        telemetry: GenerationTelemetry {
            thinking_trace,
            latency_ms,
            tokens_per_sec: tenths(measured),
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
    Ok(TextCompletion {
        text: visible,
        telemetry: GenerationTelemetry {
            thinking_trace,
            latency_ms,
            tokens_per_sec: tenths(tokens_per_sec(output_tokens, latency_ms)),
            input_tokens,
            output_tokens,
            thinking_tokens: 0,
        },
    })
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
    Ok(TextCompletion {
        text,
        telemetry: GenerationTelemetry {
            thinking_trace: None,
            latency_ms,
            tokens_per_sec: tenths(tokens_per_sec(output_tokens, latency_ms)),
            input_tokens,
            output_tokens,
            thinking_tokens,
        },
    })
}

pub(super) fn strip_markdown_json_fence(text: &str) -> &str {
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

/// The known error code in the reply `body`, without any of its other text.
pub(super) fn provider_error_code(body: &[u8]) -> &'static str {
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

#[cfg(test)]
mod tests {
    use super::super::Assessment;
    use super::*;

    fn request<'a>(model: &'a str, system: &'a str, user: &'a str) -> Request<'a> {
        Request {
            model,
            effort: ReasoningEffort::Medium,
            compat_effort: None,
            thinking_budget: None,
            system,
            user,
            max_tokens: 4096,
            schema: None,
        }
    }

    /// Prompt caches match the prompt text, so any change to it loses them.
    #[test]
    fn prompt_bodies_hold_exactly_the_expected_fields() {
        let request = request("m", "sys \"a\"", "usr\n");
        for (kind, body) in [
            (
                ProviderKind::Omlx,
                r#"{"max_tokens":4096,"messages":[{"content":"sys \"a\"","role":"system"},{"content":"usr\n","role":"user"}],"model":"m","temperature":0.2}"#,
            ),
            (
                ProviderKind::OpenAi,
                r#"{"input":"usr\n","instructions":"sys \"a\"","max_output_tokens":4096,"model":"m","reasoning":{"effort":"medium"},"store":false}"#,
            ),
            (
                ProviderKind::Anthropic,
                r#"{"max_tokens":4096,"messages":[{"content":"usr\n","role":"user"}],"model":"m","system":"sys \"a\"","temperature":0.2}"#,
            ),
        ] {
            // Whether serde_json sorts keys depends on the features of the whole build.
            assert_eq!(
                kind.body(&request),
                serde_json::from_str::<Value>(body).unwrap()
            );
        }
    }

    #[test]
    fn anthropic_request_uses_adaptive_thinking_for_claude_5_and_legacy_temperature_for_claude_4() {
        assert!(anthropic_uses_adaptive_thinking("claude-sonnet-5-6"));
        assert!(anthropic_uses_adaptive_thinking("claude-opus-5-5"));
        assert!(anthropic_uses_adaptive_thinking("claude-sonnet-4-7"));
        assert!(!anthropic_uses_adaptive_thinking(
            "claude-sonnet-4-20250514"
        ));
        assert!(!anthropic_uses_adaptive_thinking(
            "claude-3-7-sonnet-20250219"
        ));

        let v5 = ProviderKind::Anthropic.body(&request("claude-sonnet-5-6", "sys", "usr"));
        assert_eq!(v5["thinking"]["type"], "adaptive");
        assert_eq!(v5["output_config"]["effort"], "medium");
        assert!(v5.get("temperature").is_none());

        let v4 = ProviderKind::Anthropic.body(&request("claude-sonnet-4-20250514", "sys", "usr"));
        assert!(v4.get("thinking").is_none());
        assert_eq!(v4["temperature"], json!(CHAT_TEMPERATURE));

        assert_eq!(
            ProviderKind::Anthropic.headers("sk-ant-secret"),
            ["x-api-key: sk-ant-secret", "anthropic-version: 2023-06-01"]
        );
        assert_eq!(
            ProviderKind::OpenAi.headers("sk-secret"),
            ["Authorization: Bearer sk-secret"]
        );
        assert!(ProviderKind::Omlx.headers("").is_empty());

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
    fn compatible_chat_extracts_think_tags_fences_and_telemetry() {
        let input = json!({"output_language":"de"});
        let prompt = "Eigene Anweisung\nExplain {cube} decisions.";
        let user = input.to_string();
        let mut request = request("model", prompt, &user);
        request.schema = Some(report_schema());
        let responses = ProviderKind::OpenAi.body(&request);
        let chat = ProviderKind::OpenAiCompatible.body(&request);
        assert_eq!(responses["instructions"], prompt);
        assert_eq!(responses["input"], input.to_string());
        assert_eq!(chat["max_tokens"], 4096);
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
        // Only a local server is asked to enforce the schema. The rest is the same.
        assert!(chat.get("response_format").is_none());
        let mut local = ProviderKind::Omlx.body(&request);
        let format = local
            .as_object_mut()
            .unwrap()
            .remove("response_format")
            .unwrap();
        assert_eq!(format["type"], "json_schema");
        assert_eq!(format["json_schema"]["strict"], true);
        assert_eq!(
            format["json_schema"]["schema"],
            responses["text"]["format"]["schema"]
        );
        assert_eq!(local, chat);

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
        let mut request = request("gpt-6.2-sol", "Assess the target player.", "{}");
        request.schema = Some(report_schema());
        let request = ProviderKind::OpenAi.body(&request);
        assert_eq!(request["model"], "gpt-6.2-sol");
        assert_eq!(request["reasoning"]["effort"], "medium");
        assert_eq!(request["max_output_tokens"], 4096);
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
