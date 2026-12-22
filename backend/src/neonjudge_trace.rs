//! JSON contract and HTTP transport bridge for **NeonJudge** (`GET /api/benchmarks/{id}/export-inputs`
//! and `POST /api/experiments/import-traces`).
//!
//! Keeps NeonDojo's prompt templates and deterministic `position_facts` as the
//! single source of truth while feeding finished traces directly into NeonJudge's
//! deterministic code evaluators, blinded Open -> Axial Coding studio, and analytics.

use crate::{
    match_assessment::{BASE_SYSTEM_PROMPT_VERSION, is_loopback_url},
    position_explainer::{
        CandidateMoveInput, DEFAULT_BOARD_REP, EXPLAINER_TEMPLATE_VERSION, ExplainerFraming,
        ExplainerPromptMode, PositionExplainOutput, PositionExplainRequest,
    },
    position_facts::{FACTS_SCHEMA_VERSION, MatchContextInput},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::process::Stdio;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Debug, Clone, Deserialize)]
pub struct NeonJudgeBoardPayload {
    pub points: Vec<i32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NeonJudgeExportItem {
    pub benchmark_item_id: i64,
    #[serde(default)]
    pub dataset_split: String,
    #[serde(default = "default_contrast")]
    pub framing_mode: String,
    pub xgid: String,
    pub dice: [i32; 2],
    #[serde(default)]
    pub match_length: i32,
    #[serde(default)]
    pub away_player: i32,
    #[serde(default)]
    pub away_opp: i32,
    #[serde(default)]
    pub crawford: bool,
    #[serde(default = "default_one")]
    pub cube_value: i32,
    #[serde(default)]
    pub cube_owner: i32,
    #[serde(default)]
    pub target_move: Option<String>,
    #[serde(default)]
    pub contrast_move: Option<String>,
    #[serde(default)]
    pub recorded_move: Option<String>,
    #[serde(default)]
    pub best_move: Option<String>,
    pub board: NeonJudgeBoardPayload,
    #[serde(default)]
    pub candidates: Vec<CandidateMoveInput>,
}

fn default_contrast() -> String {
    "contrast".into()
}

fn default_one() -> i32 {
    1
}

/// Deserialized payload from NeonJudge `GET /api/benchmarks/{id}/export-inputs`.
#[derive(Debug, Clone, Deserialize)]
pub struct NeonJudgeExportManifest {
    pub schema_version: String,
    pub benchmark_id: i64,
    pub benchmark_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub item_count: usize,
    pub items: Vec<NeonJudgeExportItem>,
}

impl NeonJudgeExportItem {
    pub fn to_explain_request(
        &self,
        prompt_mode: ExplainerPromptMode,
        framing_override: Option<ExplainerFraming>,
        custom_coaching_prompt: Option<String>,
        language: Option<String>,
    ) -> Result<PositionExplainRequest> {
        let local_board: [i32; 26] = self.board.points.as_slice().try_into().map_err(|_| {
            anyhow::anyhow!(
                "benchmark item {} board does not have 26 slots",
                self.benchmark_item_id
            )
        })?;
        let framing = match framing_override {
            Some(f) => f,
            None => {
                ExplainerFraming::parse(&self.framing_mode).unwrap_or(ExplainerFraming::Contrast)
            }
        };
        let target = self
            .target_move
            .clone()
            .or_else(|| self.best_move.clone())
            .or_else(|| self.recorded_move.clone());
        Ok(PositionExplainRequest {
            local_board,
            dice: self.dice,
            match_context: MatchContextInput {
                match_length: self.match_length,
                away_player: (self.match_length > 0).then_some(self.away_player),
                away_opponent: (self.match_length > 0).then_some(self.away_opp),
                crawford: self.crawford,
                cube_value: self.cube_value.max(1),
                cube_owner_relative: self.cube_owner,
            },
            game_context: None,
            prompt_mode,
            framing,
            target_move: target,
            contrast_move: self.contrast_move.clone(),
            candidates: self.candidates.clone(),
            custom_coaching_prompt,
            language,
        })
    }
}

/// One trace entry in NeonJudge `POST /api/experiments/import-traces`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NeonJudgeTraceItem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub benchmark_item_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xgid: Option<String>,
    pub sample_index: usize,
    pub rendered_prompt_text: String,
    pub response_text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_trace: Option<String>,
    pub latency_ms: u64,
    pub tokens_per_sec: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub thinking_tokens: u64,
    pub cost_usd: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}

/// Top-level payload accepted by NeonJudge `POST /api/experiments/import-traces`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NeonJudgeTraceImportRequest {
    pub benchmark_id: i64,
    pub source_app: String,
    pub model_provider: String,
    pub model_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_label: Option<String>,
    pub prompt_mode: String,
    pub board_rep: String,
    pub framing_mode: String,
    pub metadata: Value,
    pub traces: Vec<NeonJudgeTraceItem>,
}

impl NeonJudgeTraceItem {
    pub fn from_explain_output(
        benchmark_item_id: Option<i64>,
        xgid: Option<String>,
        sample_index: usize,
        out: &PositionExplainOutput,
    ) -> Self {
        Self {
            benchmark_item_id,
            xgid,
            sample_index,
            rendered_prompt_text: out.rendered.full_text.clone(),
            response_text: out.response_text.clone(),
            thinking_trace: out.telemetry.thinking_trace.clone(),
            latency_ms: out.telemetry.latency_ms,
            tokens_per_sec: out.telemetry.tokens_per_sec,
            input_tokens: out.telemetry.input_tokens,
            output_tokens: out.telemetry.output_tokens,
            thinking_tokens: out.telemetry.thinking_tokens,
            cost_usd: 0.0,
            error_message: out.error_message.clone(),
        }
    }
}

/// Build the full `POST /api/experiments/import-traces` envelope with NeonDojo provenance metadata.
#[allow(clippy::too_many_arguments)]
pub fn build_import_request(
    benchmark_id: i64,
    model_provider: &str,
    model_id: &str,
    effort: Option<String>,
    prompt_label: String,
    prompt_mode: ExplainerPromptMode,
    framing_mode: &str,
    traces: Vec<NeonJudgeTraceItem>,
) -> NeonJudgeTraceImportRequest {
    NeonJudgeTraceImportRequest {
        benchmark_id,
        source_app: "neondojo".into(),
        model_provider: model_provider.to_owned(),
        model_id: model_id.to_owned(),
        effort,
        prompt_label: Some(prompt_label),
        prompt_mode: prompt_mode.as_str().to_owned(),
        board_rep: DEFAULT_BOARD_REP.to_owned(),
        framing_mode: framing_mode.to_owned(),
        metadata: json!({
            "neondojo_version": env!("CARGO_PKG_VERSION"),
            "facts_schema_version": FACTS_SCHEMA_VERSION,
            "base_system_prompt_version": BASE_SYSTEM_PROMPT_VERSION,
            "explainer_template_version": EXPLAINER_TEMPLATE_VERSION,
        }),
        traces,
    }
}

/// Fetch `GET {base_url}/api/benchmarks/{benchmark_id}/export-inputs` from a running NeonJudge instance.
pub async fn fetch_benchmark_inputs(
    neonjudge_url: &str,
    benchmark_id: i64,
) -> Result<NeonJudgeExportManifest> {
    let base = neonjudge_url.trim().trim_end_matches('/');
    let endpoint = format!("{base}/api/benchmarks/{benchmark_id}/export-inputs");
    let body = curl_json_request("GET", &endpoint, None).await?;
    serde_json::from_slice(&body).context("failed to parse NeonJudge export-inputs manifest")
}

/// Upload traces directly to `POST {base_url}/api/experiments/import-traces`.
pub async fn push_traces_to_neonjudge(
    neonjudge_url: &str,
    payload: &NeonJudgeTraceImportRequest,
) -> Result<Value> {
    let base = neonjudge_url.trim().trim_end_matches('/');
    let endpoint = format!("{base}/api/experiments/import-traces");
    let json_body = serde_json::to_string(payload)?;
    let body = curl_json_request("POST", &endpoint, Some(&json_body)).await?;
    serde_json::from_slice(&body).context("failed to parse NeonJudge import-traces response")
}

async fn curl_json_request(method: &str, endpoint: &str, body: Option<&str>) -> Result<Vec<u8>> {
    let loopback = is_loopback_url(endpoint);
    if !loopback && !endpoint.starts_with("https://") {
        bail!("refusing non-loopback HTTP NeonJudge URL: {endpoint}");
    }
    let mut cmd = tokio::process::Command::new("/usr/bin/curl");
    cmd.arg("-q").args([
        "--silent",
        "--show-error",
        "--max-time",
        "120",
        "--connect-timeout",
        "10",
        "--proto",
        if loopback { "=http,https" } else { "=https" },
        "-X",
        method,
        "--header",
        "Content-Type: application/json",
        "--write-out",
        "\n%{http_code}",
        "--globoff",
    ]);
    if loopback {
        cmd.args(["--noproxy", "*"]);
    }
    if body.is_some() {
        cmd.args(["--data-binary", "@-"]);
    }
    let mut child = cmd
        .arg(endpoint)
        .stdin(if body.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("failed to spawn /usr/bin/curl")?;
    if let Some(payload) = body
        && let Some(mut stdin) = child.stdin.take()
    {
        stdin.write_all(payload.as_bytes()).await?;
    }
    let mut raw = Vec::new();
    let mut err_buf = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        stdout.read_to_end(&mut raw).await?;
    }
    if let Some(mut stderr) = child.stderr.take() {
        stderr.read_to_end(&mut err_buf).await?;
    }
    let status = child.wait().await?;
    ensure!(
        status.success(),
        "curl {method} {endpoint} failed: {}",
        String::from_utf8_lossy(&err_buf)
    );
    let split = raw
        .iter()
        .rposition(|&b| b == b'\n')
        .context("missing HTTP status line from curl")?;
    let resp_body = &raw[..split];
    let http_code: u16 = std::str::from_utf8(&raw[split + 1..])?.trim().parse()?;
    ensure!(
        (200..300).contains(&http_code),
        "NeonJudge returned HTTP {http_code}: {}",
        String::from_utf8_lossy(resp_body)
    );
    Ok(resp_body.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backgammon::initial_board;
    use crate::position_explainer::render_position_prompt;

    #[test]
    fn parses_neonjudge_export_manifest_and_serializes_import_contract() {
        let board = initial_board();
        let manifest_json = json!({
            "schema_version": "1.0",
            "benchmark_id": 5,
            "benchmark_name": "Real XG Blunders v2",
            "description": "18 positions",
            "item_count": 1,
            "items": [{
                "benchmark_item_id": 73,
                "dataset_split": "train",
                "framing_mode": "contrast",
                "xgid": "XGID=-b----E-C---eE---c-e----B-:0:0:1:31:0:0:0:7:10",
                "dice": [3, 1],
                "match_length": 7,
                "away_player": 7,
                "away_opp": 7,
                "crawford": false,
                "cube_value": 1,
                "cube_owner": 0,
                "target_move": "8/5 6/5",
                "contrast_move": "13/10 24/23",
                "board": {"points": board.as_slice()},
                "candidates": [
                    {"move": "8/5 6/5", "equity": 0.215, "diff": 0.0, "win_pct": 54.2, "gammon_pct": 15.1, "bg_pct": 0.6}
                ]
            }]
        });

        let manifest: NeonJudgeExportManifest = serde_json::from_value(manifest_json).unwrap();
        assert_eq!(manifest.schema_version, "1.0");
        assert_eq!(manifest.items.len(), 1);
        let req = manifest.items[0]
            .to_explain_request(ExplainerPromptMode::EngineGrounded, None, None, None)
            .unwrap();
        let rendered = render_position_prompt(&req).unwrap();
        let out = PositionExplainOutput {
            rendered,
            response_text: "Playing 8/5 6/5 makes the golden 5-point.".into(),
            telemetry: crate::match_assessment::GenerationTelemetry {
                thinking_trace: Some("checked pips".into()),
                latency_ms: 950,
                tokens_per_sec: 120.5,
                input_tokens: 410,
                output_tokens: 95,
                thinking_tokens: 180,
            },
            error_message: None,
            initial_violations: Vec::new(),
            final_violations: Vec::new(),
            repair_attempts: 0,
            repair_error: None,
        };
        let trace = NeonJudgeTraceItem::from_explain_output(
            Some(manifest.items[0].benchmark_item_id),
            Some(manifest.items[0].xgid.clone()),
            0,
            &out,
        );
        let import_req = build_import_request(
            manifest.benchmark_id,
            "omlx",
            "Qwen4-35B-A3B-4bit",
            None,
            "neondojo-checker-explainer-v1+facts-v1".into(),
            ExplainerPromptMode::EngineGrounded,
            "item_default",
            vec![trace],
        );
        let val = serde_json::to_value(&import_req).unwrap();
        assert_eq!(val["benchmark_id"], 5);
        assert_eq!(val["source_app"], "neondojo");
        assert_eq!(val["board_rep"], DEFAULT_BOARD_REP);
        assert_eq!(
            val["prompt_label"],
            "neondojo-checker-explainer-v1+facts-v1"
        );
        assert_eq!(val["traces"][0]["benchmark_item_id"], 73);
        assert_eq!(val["traces"][0]["tokens_per_sec"], 120.5);
    }
}
