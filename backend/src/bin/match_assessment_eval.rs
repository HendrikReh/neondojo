//! Assesses one saved match with one model, as NeonDojo does, and writes the
//! input, raw reply, telemetry and report as JSON. The files hold the user's
//! match, so keep them out of Git.

use anyhow::{Context, Result, bail};
use neondojo::match_assessment::{
    AssessmentPrompts, AssessmentProvider, ReasoningEffort, TrialMatch, check_reply, run_trial,
    trial_input,
};
use serde_json::json;
use std::path::PathBuf;

const USAGE: &str = "match_assessment_eval --match <match.json> --out <result.json>
    [--input-only]                write only what the model would be told
    [--provider-url <url>] [--model <name>] [--reasoning-effort <effort>]
    [--prompt <name>]             a default prompt, Match coach if omitted
    [--language en|de]            English if omitted
    [--dotenv <file>]             holds the provider key, .env if omitted
match_assessment_eval --recheck <result.json> --out <result.json>
                                  apply the current rules to a saved reply";

#[tokio::main]
async fn main() -> Result<()> {
    let (mut source, mut out, mut input_only) = (None, None, false);
    let mut recheck = None;
    let (mut url, mut model, mut effort) = (None, None, None);
    let mut prompt = "Match coach".to_owned();
    let mut language = "en".to_owned();
    let mut dotenv = PathBuf::from(".env");
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = || args.next().with_context(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--match" => source = Some(PathBuf::from(value()?)),
            "--out" => out = Some(PathBuf::from(value()?)),
            "--input-only" => input_only = true,
            "--recheck" => recheck = Some(PathBuf::from(value()?)),
            "--provider-url" => url = Some(value()?),
            "--model" => model = Some(value()?),
            "--reasoning-effort" => {
                effort = Some(ReasoningEffort::parse(&value()?).context("Unknown effort")?);
            }
            "--prompt" => prompt = value()?,
            "--language" => language = value()?,
            "--dotenv" => dotenv = PathBuf::from(value()?),
            _ => bail!("Unknown option {flag}\n\n{USAGE}"),
        }
    }
    let out = out.context(USAGE)?;
    if let Some(saved) = recheck {
        // The current rules on a saved reply, without asking the model again.
        let mut result: serde_json::Value = serde_json::from_slice(&std::fs::read(saved)?)?;
        let reply = result["reply"].as_str().context("No reply was saved")?;
        let checked = check_reply(reply, &result["input"]);
        result["error"] = json!(checked.as_ref().err());
        result["assessment"] = json!(checked.ok());
        std::fs::write(&out, serde_json::to_vec_pretty(&result)?)?;
        return Ok(());
    }
    let source = source.context(USAGE)?;
    let source: TrialMatch = serde_json::from_slice(&std::fs::read(&source)?)
        .with_context(|| format!("Read {}", source.display()))?;
    let input = trial_input(&source, &language)?;
    let result = if input_only {
        json!({ "input": input })
    } else {
        let prompts = AssessmentPrompts::default();
        let prompt = prompts
            .entries
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(&prompt))
            .with_context(|| format!("No default prompt is named {prompt}"))?;
        let dotenv = std::fs::read(dotenv).unwrap_or_default();
        let provider = AssessmentProvider::from_env_layers(&[dotenv])
            .with_overrides(url.as_deref(), model.as_deref(), None)
            .context("The configured key belongs to another provider")?
            .with_thinking_overrides(effort, None);
        if !provider.configured() {
            bail!("The AI provider is not configured");
        }
        serde_json::to_value(run_trial(&provider, &prompt.text, input).await)?
    };
    std::fs::write(&out, serde_json::to_vec_pretty(&result)?)?;
    Ok(())
}
