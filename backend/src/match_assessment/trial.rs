//! A match assessment outside the app, for comparing models. It takes the same
//! path as a queued job and also keeps the raw reply and its telemetry.
use super::{
    Assessment, AssessmentProvider, GenerationTelemetry, compose_system_prompt, evidence, provider,
};
use crate::play::PlaySession;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A finished match with its analysis, as the library saves a report.
#[derive(Deserialize)]
pub struct TrialMatch {
    pub session: PlaySession,
    pub sgf: String,
}

#[derive(Serialize)]
pub struct Trial {
    pub model: String,
    pub reasoning_effort: Option<&'static str>,
    /// What the model was told about the match.
    pub input: Value,
    pub reply: Option<String>,
    pub telemetry: Option<GenerationTelemetry>,
    /// The report, if the app would show it.
    pub assessment: Option<Assessment>,
    /// The code the app would save with a failed job.
    pub error: Option<&'static str>,
}

/// The input for a match, without asking a model.
pub fn trial_input(source: &TrialMatch, language: &str) -> anyhow::Result<Value> {
    evidence::build(&source.session, &source.sgf, language)
}

/// The report the app would save for a model's `reply`, or the code of its error.
pub fn check_reply(reply: &str, input: &Value) -> Result<Assessment, &'static str> {
    evidence::accept(provider::parse_report(reply)?, input).ok_or("invalid_report")
}

/// Assess `input` with the provider's model and the coaching prompt `prompt`.
pub async fn run_trial(provider: &AssessmentProvider, prompt: &str, input: Value) -> Trial {
    let effort = provider.reasoning_effort();
    let reply = provider
        .report_reply(
            provider.model(),
            effort,
            &compose_system_prompt(prompt),
            &input,
        )
        .await;
    let report = match &reply {
        Ok(reply) => check_reply(&reply.text, &input),
        Err(code) => Err(*code),
    };
    let (assessment, error) = match report {
        Ok(report) => (Some(report), None),
        Err(code) => (None, Some(code)),
    };
    let (reply, telemetry) = reply
        .ok()
        .map(|reply| (reply.text, reply.telemetry))
        .unzip();
    Trial {
        model: provider.model().to_owned(),
        reasoning_effort: effort.map(|effort| effort.as_str()),
        input,
        reply,
        telemetry,
        assessment,
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::match_assessment::{
        AssessmentPrompts, BASE_SYSTEM_PROMPT, ReasoningEffort, TopicName,
        tests::{FINISHED_SGF, finished_match},
    };
    use serde_json::json;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use uuid::Uuid;

    /// A valid report whose key decision cites `evidence_ref`.
    fn report(evidence_ref: &str) -> String {
        let topics: Vec<_> = TopicName::ALL
            .into_iter()
            .map(|topic| json!({ "topic": topic, "observation": "text", "evidence_refs": [] }))
            .collect();
        json!({
            "summary": "text", "next_match_focus": "text", "topics": topics,
            "key_decisions": [
                { "evidence_ref": evidence_ref, "explanation": "text", "next_question": "text" }
            ],
            "training": [], "limitations": [],
        })
        .to_string()
    }

    /// A local model that answers one request with `content`, and what it was sent.
    async fn ask(content: &str, prompt: &str, input: Value) -> (Trial, Value) {
        let model = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let provider = AssessmentProvider::from_settings(
            &format!("http://{}/v1", model.local_addr().unwrap()),
            "local",
            ReasoningEffort::Low,
            String::new(),
        )
        .unwrap();
        let body = json!({
            "choices": [{ "message": { "content": content }, "finish_reason": "stop" }],
            "usage": { "prompt_tokens": 7, "completion_tokens": 5 },
        })
        .to_string();
        let server = tokio::spawn(async move {
            let (mut stream, _) = model.accept().await.unwrap();
            let mut received = Vec::new();
            let request = loop {
                assert_ne!(stream.read_buf(&mut received).await.unwrap(), 0);
                let Some(end) = received.windows(4).position(|part| part == b"\r\n\r\n") else {
                    continue;
                };
                // The body is complete as soon as it parses.
                if let Ok(request) = serde_json::from_slice(&received[end + 4..]) {
                    break request;
                }
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all((head + &body).as_bytes()).await.unwrap();
            request
        });
        let trial = run_trial(&provider, prompt, input).await;
        (trial, server.await.unwrap())
    }

    #[tokio::test]
    async fn a_trial_asks_like_the_app_and_keeps_the_reply_of_a_rejected_report() {
        let source: TrialMatch = serde_json::from_value(json!({
            "session": finished_match(Uuid::new_v4()), "sgf": FINISHED_SGF,
        }))
        .unwrap();
        let input = trial_input(&source, "en").unwrap();
        let known = input["decision_evidence"][0]["evidence_ref"]
            .as_str()
            .unwrap();
        let prompt = &AssessmentPrompts::default().entries[0].text;

        let (trial, request) = ask(&report(known), prompt, input.clone()).await;
        let system = request["messages"][0]["content"].as_str().unwrap();
        assert!(system.starts_with(BASE_SYSTEM_PROMPT));
        assert!(system.contains(prompt.as_str()));
        let user = request["messages"][1]["content"].as_str().unwrap();
        assert_eq!(serde_json::from_str::<Value>(user).unwrap(), input);
        assert_eq!(trial.error, None);
        assert_eq!(
            trial.assessment.unwrap().key_decisions[0].evidence_ref,
            known
        );
        assert_eq!(trial.telemetry.unwrap().output_tokens, 5);

        // The app would only show an error. A comparison needs the reply too.
        let invented = report("9:99");
        let (trial, _) = ask(&invented, prompt, input.clone()).await;
        assert_eq!(trial.error, Some("invalid_report"));
        assert!(trial.assessment.is_none());
        assert_eq!(trial.reply.as_deref(), Some(invented.as_str()));
        assert_eq!(
            check_reply(&invented, &input).unwrap_err(),
            "invalid_report"
        );
        assert!(check_reply(&report(known), &input).is_ok());
    }
}
