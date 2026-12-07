//! Delphi TRolloutContext in the optional XG2 temp.xgr member. The record
//! uses native field alignment (8-byte Doubles), not packed field alignment.
use super::container::{bool_at, f32_at, f64_at, i32_at, u32_at};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::ToSchema;

const CONTEXT_BYTES: usize = 2184;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct XgRolloutDetail {
    pub engine_version: Option<String>,
    pub settings: XgRolloutSettings,
    pub level_names: BTreeMap<String, String>,
    pub extended: bool,
    pub user_interrupted: bool,
    pub double_first: bool,
    pub duration_seconds: f64,
    pub lines: Vec<XgRolloutLine>,
    /// Preserve the unplayed second result buffer for single-line checker trials.
    pub inactive_secondary: Option<XgRawRolloutLine>,
    pub previous: XgPreviousEvaluation,
    pub first_rolls: Vec<XgFirstRoll>,
    pub fixed: i32,
    pub filler: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct XgRolloutSettings {
    pub truncated: bool,
    pub error_limited: bool,
    pub truncation: i32,
    pub min_trials: i32,
    pub error_limit: f64,
    pub max_trials: i32,
    pub checker_level_early: i32,
    pub checker_level_late: i32,
    pub level_cutoff: i32,
    pub variance_reduction: bool,
    pub cubeless: bool,
    pub time_limited: bool,
    pub cube_level_early: i32,
    pub cube_level_late: i32,
    pub time_limit_minutes: u32,
    pub bearoff_truncation: i32,
    pub effective_seed: i32,
    pub configured_seed: i32,
    pub roll_both: bool,
    pub search_interval: f64,
    pub met: i32,
    pub first_roll: bool,
    pub do_double: bool,
    pub truncation_level: i32,
    pub multiple_min_trials: i32,
    pub multiple_stop_all: bool,
    pub multiple_stop_one: bool,
    pub multiple_stop_all_value: f64,
    pub multiple_stop_one_value: f64,
    pub as_take: bool,
    pub dice_rotation: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct XgRolloutOutcomes {
    pub lose_backgammon: f64,
    pub lose_gammon: f64,
    pub lose: f64,
    pub win: f64,
    pub win_gammon: f64,
    pub win_backgammon: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct XgRawRolloutLine {
    pub raw_result: [f64; 7],
    /// XG's Mwc1/2 slot contains point equity in money sessions.
    pub raw_mwc: f64,
    pub raw_confidence_95: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct XgRolloutLine {
    pub label: String,
    pub trials: i32,
    /// Normalized equity and probabilities from the checker mover or doubler.
    pub equity: Option<f64>,
    pub outcomes: Option<XgRolloutOutcomes>,
    /// XG's reported 95% confidence half-width on normalized equity.
    pub confidence_95: Option<f64>,
    #[serde(flatten)]
    pub raw: XgRawRolloutLine,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct XgFirstRoll {
    /// XG slot 0 aggregates all trials. Preserve source slot numbering for
    /// the others because the format also supports different dice rotations.
    pub slot: usize,
    pub trials: i32,
    pub sum1: f64,
    pub sum_squares1: f64,
    pub sum2: f64,
    pub sum_squares2: f64,
    pub deviation1: f64,
    pub deviation2: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct XgPreviousEvaluation {
    pub level: i32,
    pub raw_result: [f64; 7],
    pub no_double: f64,
    pub double_take: f64,
}

fn vector(record: &[u8], offset: usize) -> Result<[f64; 7]> {
    let mut values = [0.; 7];
    for (slot, value) in values.iter_mut().enumerate() {
        *value = f32_at(record, offset + 4 * slot)?;
    }
    Ok(values)
}

fn trial_count(record: &[u8], at: usize) -> Result<i32> {
    let count = i32_at(record, at)?;
    ensure!(count >= 0, "XG: negative rollout trial count");
    Ok(count)
}

impl XgRawRolloutLine {
    fn read(record: &[u8], result: usize, mwc: usize, error: usize) -> Result<Self> {
        Ok(Self {
            raw_result: vector(record, result)?,
            raw_mwc: f32_at(record, mwc)?,
            raw_confidence_95: f32_at(record, error)?,
        })
    }

    fn line(self, label: &str, trials: i32, checker: bool) -> Result<XgRolloutLine> {
        let present = trials > 0;
        ensure!(
            !present || self.raw_confidence_95 >= 0.,
            "XG: negative rollout confidence interval"
        );
        let [lb, lg, l, w, wg, wb, equity] = self.raw_result;
        // A checker rollout starts *after* the candidate, with the opponent
        // on roll. The retained move list and a cube rollout use the mover.
        let [
            lose_backgammon,
            lose_gammon,
            lose,
            win,
            win_gammon,
            win_backgammon,
        ] = if checker {
            [wb, wg, w, l, lg, lb]
        } else {
            [lb, lg, l, w, wg, wb]
        };
        // Some real variance-reduced records contain inconsistent outcome estimates.
        // Keep the saved equity, interval and raw vector even then.
        const ROUNDING: f64 = 16.0 * f32::EPSILON as f64;
        let valid_outcomes = [lb, lg, l, w, wg, wb]
            .iter()
            .all(|x| (0.0..=1.0).contains(x))
            && lb <= lg + ROUNDING
            && lg <= l + ROUNDING
            && wb <= wg + ROUNDING
            && wg <= w + ROUNDING
            && (l + w - 1.0).abs() <= ROUNDING;
        Ok(XgRolloutLine {
            label: label.into(),
            trials,
            equity: present.then_some(if checker { -equity } else { equity }),
            outcomes: (present && valid_outcomes).then_some(XgRolloutOutcomes {
                lose_backgammon,
                lose_gammon,
                lose,
                win,
                win_gammon,
                win_backgammon,
            }),
            confidence_95: present.then_some(self.raw_confidence_95),
            raw: self,
        })
    }
}

pub(crate) fn decode_xg_rollout(stream: &[u8], index: i32, kind: &str) -> Result<XgRolloutDetail> {
    ensure!(index != -1, "XG: no rollout reference");
    let index = usize::try_from(index).context("XG: negative rollout reference")?;
    let checker = match kind {
        "checker" => true,
        "cube" => false,
        _ => bail!("XG: unknown rollout decision kind"),
    };
    let (records, trailing) = stream.as_chunks::<CONTEXT_BYTES>();
    ensure!(
        trailing.is_empty(),
        "XG: truncated or unsupported rollout record layout"
    );
    let r = records
        .get(index)
        .context("XG: rollout reference outside companion stream")?
        .as_slice();
    let major = u16::from_le_bytes([r[2170], r[2171]]);
    let minor = u16::from_le_bytes([r[2172], r[2173]]);
    let settings = XgRolloutSettings {
        truncated: bool_at(r, 0)?,
        error_limited: bool_at(r, 1)?,
        truncation: i32_at(r, 4)?,
        min_trials: trial_count(r, 8)?,
        error_limit: f64_at(r, 16)?,
        max_trials: trial_count(r, 24)?,
        checker_level_early: i32_at(r, 28)?,
        checker_level_late: i32_at(r, 32)?,
        level_cutoff: i32_at(r, 36)?,
        variance_reduction: bool_at(r, 40)?,
        cubeless: bool_at(r, 41)?,
        time_limited: bool_at(r, 42)?,
        cube_level_early: i32_at(r, 44)?,
        cube_level_late: i32_at(r, 48)?,
        time_limit_minutes: u32_at(r, 52)?,
        bearoff_truncation: i32_at(r, 56)?,
        effective_seed: i32_at(r, 60)?,
        configured_seed: i32_at(r, 64)?,
        roll_both: bool_at(r, 68)?,
        search_interval: f32_at(r, 72)?,
        met: i32_at(r, 76)?,
        first_roll: bool_at(r, 80)?,
        do_double: bool_at(r, 81)?,
        truncation_level: i32_at(r, 2136)?,
        multiple_min_trials: trial_count(r, 2144)?,
        multiple_stop_all: bool_at(r, 2148)?,
        multiple_stop_one: bool_at(r, 2149)?,
        multiple_stop_all_value: f32_at(r, 2152)?,
        multiple_stop_one_value: f32_at(r, 2156)?,
        as_take: bool_at(r, 2160)?,
        dice_rotation: i32_at(r, 2164)?,
    };
    let primary = XgRawRolloutLine::read(r, 2028, 2084, 2020)?;
    let mut lines = vec![primary.line(
        if checker { "checker" } else { "no_double" },
        trial_count(r, 84)?,
        checker,
    )?];
    let secondary = XgRawRolloutLine::read(r, 2056, 2088, 2024)?;
    let secondary_trials = trial_count(r, 2140)?;
    let inactive_secondary = if checker && secondary_trials == 0 {
        Some(secondary)
    } else {
        lines.push(secondary.line("double_take", secondary_trials, checker)?);
        None
    };
    let first_rolls = (0..37)
        .map(|slot| -> Result<_> {
            Ok(XgFirstRoll {
                slot,
                trials: trial_count(r, 1872 + slot * 4)?,
                sum1: f64_at(r, 96 + slot * 8)?,
                sum_squares1: f64_at(r, 392 + slot * 8)?,
                sum2: f64_at(r, 688 + slot * 8)?,
                sum_squares2: f64_at(r, 984 + slot * 8)?,
                deviation1: f64_at(r, 1280 + slot * 8)?,
                deviation2: f64_at(r, 1576 + slot * 8)?,
            })
        })
        .collect::<Result<_>>()?;
    Ok(XgRolloutDetail {
        engine_version: (major != 0 || minor != 0).then(|| format!("{major}.{minor:02}")),
        level_names: [
            ("checker_level_early", settings.checker_level_early),
            ("checker_level_late", settings.checker_level_late),
            ("cube_level_early", settings.cube_level_early),
            ("cube_level_late", settings.cube_level_late),
            ("truncation_level", settings.truncation_level),
        ]
        .into_iter()
        .map(|(name, code)| (name.into(), super::analysis::level(code).0))
        .collect(),
        settings,
        extended: bool_at(r, 82)?,
        user_interrupted: bool_at(r, 2168)?,
        double_first: bool_at(r, 88)?,
        duration_seconds: f32_at(r, 2132)?,
        lines,
        inactive_secondary,
        previous: XgPreviousEvaluation {
            level: i32_at(r, 2092)?,
            raw_result: vector(r, 2096)?,
            no_double: f32_at(r, 2124)?,
            double_take: f32_at(r, 2128)?,
        },
        first_rolls,
        fixed: i32_at(r, 2176)?,
        filler: i32_at(r, 2180)?,
    })
}
