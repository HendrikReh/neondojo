//! Headless NeonDojo -> NeonJudge benchmark runner.
//!
//! Reads a NeonJudge `export-inputs` manifest (from `--inputs <file>` or directly
//! via `--fetch <neonjudge_url> --benchmark-id <id>`), executes NeonDojo's exact
//! production `position_explainer` + `position_facts` + `AssessmentProvider`
//! pipeline (defaulting to local `oMLX + Splash + DFlash2 + Qwen4` via `.env`),
//! and writes a NeonJudge `import-traces` JSON file (`--out`) and/or uploads it
//! directly (`--push <neonjudge_url>`).

use anyhow::{Context, Result, bail};
use neondojo::{
    match_assessment::{AssessmentProvider, OMLX_BASE_URL, ReasoningEffort},
    neonjudge_trace::{
        NeonJudgeExportManifest, NeonJudgeTraceItem, build_import_request, fetch_benchmark_inputs,
        push_traces_to_neonjudge,
    },
    position_explainer::{
        ExplainerFraming, ExplainerPromptMode, default_prompt_label, explain_position_with_repair,
    },
};
use std::path::PathBuf;

struct CliArgs {
    inputs: Option<PathBuf>,
    fetch_url: Option<String>,
    benchmark_id: Option<i64>,
    out: Option<PathBuf>,
    push_url: Option<String>,
    prompt_mode: ExplainerPromptMode,
    framing_override: Option<ExplainerFraming>,
    samples: usize,
    limit: Option<usize>,
    provider_url: Option<String>,
    model: Option<String>,
    api_key: Option<String>,
    prompt_label: String,
    language: Option<String>,
    max_tokens: Option<u32>,
    reasoning_effort: Option<ReasoningEffort>,
    thinking_budget: Option<u32>,
    max_repairs: usize,
    dotenv: PathBuf,
}

fn parse_args() -> Result<CliArgs> {
    let mut args = std::env::args().skip(1);
    let mut inputs = None;
    let mut fetch_url = None;
    let mut benchmark_id = None;
    let mut out = None;
    let mut push_url = None;
    let mut prompt_mode = ExplainerPromptMode::EngineGrounded;
    let mut framing_override = None;
    let mut samples = 1usize;
    let mut limit = None;
    let mut provider_url = None;
    let mut model = None;
    let mut api_key = None;
    let mut prompt_label = default_prompt_label();
    let mut language = None;
    let mut max_tokens = None;
    let mut reasoning_effort = None;
    let mut thinking_budget = None;
    let mut max_repairs = 0usize;
    let mut dotenv = PathBuf::from(".env");

    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--help" | "-h" => {
                print_usage();
                std::process::exit(0);
            }
            "--inputs" => inputs = Some(PathBuf::from(next_val(&mut args, &flag)?)),
            "--fetch" => fetch_url = Some(next_val(&mut args, &flag)?),
            "--benchmark-id" => benchmark_id = Some(next_val(&mut args, &flag)?.parse()?),
            "--out" => out = Some(PathBuf::from(next_val(&mut args, &flag)?)),
            "--push" => push_url = Some(next_val(&mut args, &flag)?),
            "--prompt-mode" => {
                prompt_mode = ExplainerPromptMode::parse(&next_val(&mut args, &flag)?)?
            }
            "--framing" => {
                let raw = next_val(&mut args, &flag)?;
                framing_override = if raw == "item_default" {
                    None
                } else {
                    Some(ExplainerFraming::parse(&raw)?)
                };
            }
            "--samples" => samples = next_val(&mut args, &flag)?.parse::<usize>()?.max(1),
            "--limit" => limit = Some(next_val(&mut args, &flag)?.parse()?),
            "--provider-url" => provider_url = Some(next_val(&mut args, &flag)?),
            "--model" => model = Some(next_val(&mut args, &flag)?),
            "--api-key" => api_key = Some(next_val(&mut args, &flag)?),
            "--prompt-label" => prompt_label = next_val(&mut args, &flag)?,
            "--language" => language = Some(next_val(&mut args, &flag)?),
            "--max-tokens" => max_tokens = Some(next_val(&mut args, &flag)?.parse()?),
            "--reasoning-effort" => {
                let raw = next_val(&mut args, &flag)?;
                reasoning_effort = Some(ReasoningEffort::parse(&raw).with_context(|| {
                    format!(
                        "invalid --reasoning-effort '{raw}' (expected low|medium|high|xhigh|max)"
                    )
                })?);
            }
            "--thinking-budget" => {
                thinking_budget = Some(next_val(&mut args, &flag)?.parse()?);
            }
            "--max-repairs" => max_repairs = next_val(&mut args, &flag)?.parse::<usize>()?.min(2),
            "--dotenv" => dotenv = PathBuf::from(next_val(&mut args, &flag)?),
            other => bail!("unknown argument: {other} (run with --help)"),
        }
    }

    if inputs.is_none() && (fetch_url.is_none() || benchmark_id.is_none()) {
        bail!(
            "provide either --inputs <manifest.json> or --fetch <neonjudge_url> --benchmark-id <id>"
        );
    }
    if out.is_none() && push_url.is_none() {
        bail!("provide at least one of --out <traces.json> or --push <neonjudge_url>");
    }

    Ok(CliArgs {
        inputs,
        fetch_url,
        benchmark_id,
        out,
        push_url,
        prompt_mode,
        framing_override,
        samples,
        limit,
        provider_url,
        model,
        api_key,
        prompt_label,
        language,
        max_tokens,
        reasoning_effort,
        thinking_budget,
        max_repairs,
        dotenv,
    })
}

fn next_val(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String> {
    args.next()
        .with_context(|| format!("missing value for {flag}"))
}

fn print_usage() {
    println!(
        "\
neonjudge_eval — Run NeonDojo's production checkerplay explainer against a NeonJudge benchmark

USAGE:
  cargo run --bin neonjudge_eval -- [OPTIONS]

INPUT (one required):
  --inputs <path>              Path to NeonJudge export-inputs JSON file
  --fetch <url>                Fetch manifest directly from NeonJudge (e.g. http://127.0.0.1:8001)
  --benchmark-id <id>          Benchmark ID to fetch (required with --fetch)

OUTPUT (at least one required):
  --out <path>                 Write ExternalTraceImportRequest JSON to file
  --push <url>                 POST traces directly to <url>/api/experiments/import-traces

EVAL & PROVIDER OPTIONS:
  --prompt-mode <mode>         engine_grounded (default) | position_only
  --framing <mode>             item_default (default) | single_best | contrast | choose_move
  --samples <N>                Repeated samples per position (default: 1)
  --limit <N>                  Run only the first N benchmark items
  --prompt-label <label>       Prompt label in NeonJudge analytics (default: {})
  --language <lang>            Optional output language hint (e.g. en, de)
  --max-tokens <N>             Completion token cap (default: 4096)
  --reasoning-effort <level>   Optional reasoning effort override (low|medium|high|xhigh|max;
                               omitted by default on oMLX so model_settings.json governs)
  --thinking-budget <N>        Optional per-request oMLX thinking_budget token cap (omitted by default)
  --max-repairs <0..2>         Deterministic verify -> self-repair turns (default: 0)
  --provider-url <url>         Override provider base URL (default: .env or {OMLX_BASE_URL})
  --model <model_id>           Override model ID (default: .env or Qwen4-35B-A3B-4bit)
  --api-key <key>              Override API key (default: .env OMLX_API_KEY / OPENAI_API_KEY,
                               kept only when --provider-url names the same base URL)
  --dotenv <path>              Path to .env file (default: .env)
",
        default_prompt_label()
    );
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = parse_args()?;

    let dotenv_bytes = match tokio::fs::read(&cli.dotenv).await {
        Ok(bytes) => vec![bytes],
        Err(_) => Vec::new(),
    };
    let env_provider = AssessmentProvider::from_env_layers(&dotenv_bytes);
    let provider = if cli.provider_url.is_some() || cli.model.is_some() || cli.api_key.is_some() {
        env_provider
            .with_overrides(
                cli.provider_url.as_deref(),
                cli.model.as_deref(),
                cli.api_key,
            )
            .context(
                "invalid provider settings (a remote --provider-url other than the configured \
                 provider needs its own --api-key)",
            )?
    } else {
        env_provider
    }
    .with_thinking_overrides(cli.reasoning_effort, cli.thinking_budget);

    let manifest: NeonJudgeExportManifest = if let Some(path) = &cli.inputs {
        let raw = tokio::fs::read(path)
            .await
            .with_context(|| format!("failed to read {}", path.display()))?;
        serde_json::from_slice(&raw)
            .with_context(|| format!("failed to parse {}", path.display()))?
    } else {
        let (Some(url), Some(id)) = (&cli.fetch_url, cli.benchmark_id) else {
            bail!("pass --inputs, or --fetch with --benchmark-id");
        };
        fetch_benchmark_inputs(url, id).await?
    };

    let total_items = cli
        .limit
        .map_or(manifest.items.len(), |n| n.min(manifest.items.len()));
    eprintln!(
        "NeonDojo Eval -> Benchmark #{} ({}) | {} item(s) x {} sample(s) | provider={} ({}) | model={} | prompt_label={}",
        manifest.benchmark_id,
        manifest.benchmark_name,
        total_items,
        cli.samples,
        provider.provider_kind().as_str(),
        provider.base_url(),
        provider.model(),
        cli.prompt_label,
    );

    let mut total_initial_flagged = 0usize;
    let mut total_repaired_clean = 0usize;
    let mut total_repair_calls = 0usize;
    let mut repair_errors = Vec::new();
    let mut traces = Vec::with_capacity(total_items * cli.samples);
    for (idx, item) in manifest.items.iter().take(total_items).enumerate() {
        let req = item.to_explain_request(
            cli.prompt_mode,
            cli.framing_override,
            None,
            cli.language.clone(),
        )?;
        for sample_index in 0..cli.samples {
            let out =
                explain_position_with_repair(&provider, &req, cli.max_tokens, cli.max_repairs)
                    .await?;
            if !out.initial_violations.is_empty() {
                total_initial_flagged += 1;
                if out.final_violations.is_empty() {
                    total_repaired_clean += 1;
                }
            }
            total_repair_calls += out.repair_attempts;
            if let Some(err) = &out.repair_error {
                repair_errors.push(serde_json::json!({
                    "benchmark_item_id": item.benchmark_item_id,
                    "sample_index": sample_index,
                    "error": err,
                }));
            }
            let mut repair_note = if out.repair_attempts > 0 {
                format!(
                    " · repaired({}x: {}->{} viol)",
                    out.repair_attempts,
                    out.initial_violations.len(),
                    out.final_violations.len()
                )
            } else if !out.initial_violations.is_empty() {
                format!(" · verifier({} viol)", out.initial_violations.len())
            } else {
                String::new()
            };
            if let Some(err) = &out.repair_error {
                repair_note.push_str(&format!(" · repair failed: {err}"));
            }
            let status = if let Some(err) = &out.error_message {
                format!("ERR: {err}")
            } else {
                format!(
                    "{:.1} tok/s · {:.1}s · {} out / {} think tok{repair_note}",
                    out.telemetry.tokens_per_sec,
                    out.telemetry.latency_ms as f64 / 1000.0,
                    out.telemetry.output_tokens,
                    out.telemetry.thinking_tokens,
                )
            };
            eprintln!(
                "  [{}/{}] item #{} (sample {}) -> {}",
                idx + 1,
                total_items,
                item.benchmark_item_id,
                sample_index,
                status
            );
            traces.push(NeonJudgeTraceItem::from_explain_output(
                Some(item.benchmark_item_id),
                Some(item.xgid.clone()),
                sample_index,
                &out,
            ));
        }
    }

    if cli.max_repairs > 0 {
        eprintln!(
            "Local verifier summary: {total_initial_flagged}/{} initially flagged, {total_repaired_clean} repaired clean ({total_repair_calls} repair call(s), {} failed).",
            traces.len(),
            repair_errors.len()
        );
    }

    let framing_mode = cli
        .framing_override
        .map_or("item_default", ExplainerFraming::as_str);
    let mut import_req = build_import_request(
        manifest.benchmark_id,
        provider.provider_kind().as_str(),
        provider.model(),
        provider.reasoning_effort().map(|e| e.as_str().to_owned()),
        cli.prompt_label,
        cli.prompt_mode,
        framing_mode,
        traces,
    );
    if let Some(meta) = import_req.metadata.as_object_mut() {
        meta.insert("max_repairs".into(), serde_json::json!(cli.max_repairs));
        meta.insert(
            "verifier_initial_flagged".into(),
            serde_json::json!(total_initial_flagged),
        );
        meta.insert(
            "verifier_repaired_clean".into(),
            serde_json::json!(total_repaired_clean),
        );
        meta.insert(
            "verifier_repair_calls".into(),
            serde_json::json!(total_repair_calls),
        );
        meta.insert("verifier_repair_errors".into(), repair_errors.into());
        if let Some(budget) = provider.thinking_budget() {
            meta.insert("thinking_budget".into(), serde_json::json!(budget));
        }
    }

    if let Some(out_path) = &cli.out {
        let json = serde_json::to_string_pretty(&import_req)?;
        tokio::fs::write(out_path, json)
            .await
            .with_context(|| format!("failed to write {}", out_path.display()))?;
        eprintln!(
            "Wrote {} trace(s) to {}",
            import_req.traces.len(),
            out_path.display()
        );
    }

    if let Some(push_url) = &cli.push_url {
        let reply = push_traces_to_neonjudge(push_url, &import_req).await?;
        let run_id = reply["run"]["id"].as_i64().unwrap_or_default();
        let passed = reply["run"]["code_eval_pass_count"]
            .as_i64()
            .unwrap_or_default();
        let total = reply["run"]["response_count"].as_i64().unwrap_or_default();
        eprintln!(
            "Uploaded to {push_url}: Run #{run_id} created ({passed}/{total} passed deterministic code checks)."
        );
    }

    Ok(())
}
