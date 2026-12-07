use super::{
    Competitor, DiceMode, Series, SeriesConfig, checkpoint, dice, progress::ProgressReporter,
    sqlite,
};
use crate::{
    api::AppState,
    engine::Engine,
    import::{ImportedMatch, parse_sgf, sgf::escape_value},
    
    play::engine_match::{self, DuelPlayback, DuelUnit, GameDice, SideCost},
    store::MatchImport,
};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::sync::broadcast;
use uuid::Uuid;

pub(crate) const ENGINE_DUELS_DATABASE_ID: Uuid = Uuid::from_u128(5);
const IDLE_POLL_INTERVAL: Duration = Duration::from_secs(10);

pub async fn worker(state: AppState) {
    loop {
        tokio::select! {
            _ = state.shutdown.cancelled() => break,
            result = async {
                let Some(_access) = state
                    .backup
                    .try_background(crate::database_backup::BackgroundWork::EngineDuel)
                else {
                    return Ok(false);
                };
                run_one_with_updates(
                    state.library(),
                    state.engine.binary(),
                    Some(&state.engine_match_updates),
                )
                .await
            } => match result {
                Ok(true) => {
                    state.wake_browse_full();
                    continue;
                }
                Ok(false) => {}
                Err(error) => tracing::error!(%error, "Engine match worker error"),
            },
        }
        tokio::select! {
            _ = state.shutdown.cancelled() => break,
            _ = state.duel_wake.notified() => {}
            _ = tokio::time::sleep(IDLE_POLL_INTERVAL) => {}
        }
    }
}

#[cfg(test)]
pub(super) async fn run_one(pool: &PgPool) -> Result<bool> {
    let default_gnubg = std::env::var("GNUBG_BIN").unwrap_or_else(|_| "gnubg".into());
    run_one_with_updates(pool.into(), &default_gnubg, None).await
}

/// Run the next queued series on `store` to its end; whether one was queued.
pub(crate) async fn run_one_with_updates(
    store: &'_ crate::sqlite_store::Store,
    default_gnubg: &str,
    updates: Option<&broadcast::Sender<Uuid>>,
) -> Result<bool> {
    let token = Uuid::new_v4();
    let Some((series, claimed_at)) = claim_in(store, token).await? else {
        return Ok(false);
    };
    if let Some(tx) = updates {
        let _ = tx.send(series.id);
    }
    let owner = crate::worker_lease::Owner::EngineDuel;
    let watch = async {
        {
                crate::worker_lease::watch_library(owner, store, series.id, token, claimed_at)
                    .await
            }
    };
    let result = tokio::select! {
        result = execute(store, &series, default_gnubg, token, updates) => result,
        lost = watch => match lost {
            Ok(()) => {
                if let Some(tx) = updates {
                    let _ = tx.send(series.id);
                }
                return Ok(true);
            }
            Err(error) => Err(error),
        },
    };
    if let Err(error) = result {
        let message = format!("{error:#}");
        if fail_in(store, series.id, token, &message).await? {
            tracing::warn!(series = %series.id, error = %message, "Engine match series failed");
        } else {
            // Cancelled, or another worker owns the series after a lost lease.
            tracing::info!(series = %series.id, error = %message, "Engine match worker stopped without owning the series");
        }
    }
    if let Some(tx) = updates {
        let _ = tx.send(series.id);
    }
    Ok(true)
}

/// Requeue or fail the series whose lease expired, then claim the oldest
/// queued series for `token` while none runs.
pub(super) async fn claim_in(
    store: &'_ crate::sqlite_store::Store,
    token: Uuid,
) -> Result<Option<(Series, tokio::time::Instant)>> {
    sqlite::claim(store, token).await
}

/// Fail the series the lease `token` holds with `message`; whether it held it.
pub(super) async fn fail_in(
    store: &'_ crate::sqlite_store::Store,
    id: Uuid,
    token: Uuid,
    message: &str,
) -> Result<bool> {
    Ok(sqlite::fail(store, id, token, message.to_owned()).await?)
}


async fn verify_host_paths(
    store: &'_ crate::sqlite_store::Store,
    series: &Series,
    default_gnubg: &str,
) -> Result<()> {
    let saved_gnubg: Option<String> = store.read(sqlite::saved_gnubg_path).await?;
    let configured_gnubg = saved_gnubg
        .filter(|path: &String| !path.is_empty())
        .unwrap_or_else(|| default_gnubg.to_owned());
    let resolved_gnubg = crate::engine::resolve_binary_async(&configured_gnubg)
        .await
        .ok();
    for side in [&series.engines.a, &series.engines.b] {
        ensure!(
            !side.gnubg_path.is_empty(),
            "Saved duel is missing a host GNUbg path"
        );
        let matches_gnubg = side.gnubg_path == configured_gnubg
            || resolved_gnubg.as_deref() == Some(side.gnubg_path.as_str())
            || (resolved_gnubg.is_some()
                && crate::engine::resolve_binary_async(&side.gnubg_path)
                    .await
                    .ok()
                    .as_deref()
                    == resolved_gnubg.as_deref());
        ensure!(
            matches_gnubg,
            "Saved duel GNUbg executable does not match the configured host installation"
        );
    }
    Ok(())
}

async fn execute(
    store: &'_ crate::sqlite_store::Store,
    series: &Series,
    default_gnubg: &str,
    token: Uuid,
    updates: Option<&broadcast::Sender<Uuid>>,
) -> Result<()> {
    ensure!(
        series.dice_version == dice::VERSION,
        "Unsupported saved dice version"
    );
    verify_host_paths(store, series, default_gnubg).await?;
    let rules = Engine::new(series.engines.a.gnubg_path.clone())
        .with_threads(
            series
                .engines
                .a
                .gnubg_threads
                .or(series.engines.b.gnubg_threads),
        )
        .with_expected_version(Some(series.engines.rules_version.clone()));
    let a = series.engines.a.engine()?;
    let b = series.engines.b.engine()?;
    for bot in [&a, &b] {
        ensure!(
            bot.id().plays(),
            "{} cannot play engine duels",
            bot.id().display_name()
        );
    }
    let workers = crate::engines::DuelWorkers::new([&a, &b].map(|bot| match bot {
        crate::engines::AnalysisEngine::NeonGammon(engine) => Some(engine.snapshot()),
        crate::engines::AnalysisEngine::Gnubg(_)
        | crate::engines::AnalysisEngine::TachiAi(_)
        | crate::engines::AnalysisEngine::PureTd(_) => None,
    }));
    let configuration = &series.configuration;
    let unit = configuration.unit()?;
    let mut progress = ProgressReporter::new(store, updates, series, token, unit);
    for index in series.completed_matches..series.total_matches {
        let plan = match_plan(configuration, index);
        let mut sides = [(&a, configuration.a.plies), (&b, configuration.b.plies)];
        if plan.swapped {
            sides.swap(0, 1);
        }
        let resume = checkpoint::load_in(store, series.id, index).await?;
        let initial = resume
            .as_ref()
            .map_or_else(Default::default, |saved| saved.state.progress);
        progress.start_unit(index, plan.swapped, initial).await;
        let finished = engine_match::play_with_workers(
            DuelPlayback {
                rules: &rules,
                sides,
                unit,
                swapped: plan.swapped,
            },
            &workers,
            resume,
            |game| {
                Ok(GameDice {
                    opening: dice::opening(plan.seed, game)?,
                    turns: dice::turns(plan.seed, game),
                })
            },
            |previous, sgf, saved| {
                let write = checkpoint::save(store, series.id, token, index, previous, sgf, saved);
                let report = progress.publish(index, plan.swapped, saved.progress);
                async move {
                    write.await?;
                    report.await;
                    Ok(())
                }
            },
        )
        .await?;
        let mut scores = finished.scores;
        let mut costs = finished.costs;
        let mut outcomes = finished.outcomes;
        if plan.swapped {
            scores.swap(0, 1);
            costs.swap(0, 1);
            if let Some(outcomes) = outcomes.as_mut() {
                outcomes.swap(0, 1);
            }
        }
        let [cost_a, cost_b] = costs.map(|side| side.map(stored_cost).transpose());
        let (cost_a, cost_b) = (cost_a?, cost_b?);
        match unit {
            DuelUnit::Match { length } => ensure!(
                (scores[0] >= length) ^ (scores[1] >= length) && outcomes.is_none(),
                "Missing native match winner"
            ),
            DuelUnit::MoneyCubeless { games } => {
                let counts = outcomes.context("Missing cubeless money game results")?;
                let points = |side: [i32; 3]| side[0] + 2 * side[1] + 3 * side[2];
                ensure!(
                    finished.games == games
                        && counts.iter().flatten().sum::<i32>() == games
                        && scores == counts.map(points),
                    "Inconsistent cubeless money block result"
                );
            }
        }
        // Stored as A single, gammon, backgammon, then B; only for money blocks.
        let stored_outcomes = outcomes.map(|counts| counts.concat());
        let archive = prepare_archive(series, index, &finished.sgf).await?;
        let prepared = archive.prepare().await?;
        let result = UnitResult {
            seed: plan.seed,
            scores,
            games: finished.games,
            costs: [cost_a, cost_b],
            outcomes: stored_outcomes,
        };
        commit_in(
            store,
            series.id,
            token,
            index,
            prepared,
            &archive.sgf,
            result,
        )
        .await?;
        if let Some(tx) = updates {
            let _ = tx.send(series.id);
        }
    }
    workers.shutdown().await?;
    Ok(())
}

/// A finished unit in series A/B order, as `engine_match_results` stores it.
pub(crate) struct UnitResult {
    pub seed: Uuid,
    pub scores: [i32; 2],
    pub games: i32,
    pub costs: [Option<(i64, i64, i32)>; 2],
    /// A single, gammon, backgammon, then B; only for money blocks.
    pub outcomes: Option<Vec<i32>>,
}

/// Publish the unit `index` the lease `token` played: advance the series,
/// archive its match, store its result and drop its live state.
pub(super) async fn commit_in(
    store: &'_ crate::sqlite_store::Store,
    id: Uuid,
    token: Uuid,
    index: i32,
    prepared: MatchImport<'_>,
    sgf: &str,
    result: UnitResult,
) -> Result<()> {
    {let library = store; 
            let committed = sqlite::commit_unit(
                library,
                id,
                token,
                index,
                prepared.into(),
                sgf.to_owned(),
                result,
            )
            .await?;
            ensure!(committed, "Engine match checkpoint lost its lease");
            Ok(())
        }
}


pub(super) struct DuelArchive {
    filename: String,
    sgf: String,
    imported: ImportedMatch,
}

impl DuelArchive {
    /// The archived SGF, as the unit's result stores it.
    #[cfg(test)]
    pub fn sgf(&self) -> &str {
        &self.sgf
    }

    pub async fn prepare(&self) -> Result<MatchImport<'_>> {
        MatchImport::prepare(
            &self.filename,
            "sgf",
            self.sgf.as_bytes(),
            &self.sgf,
            &self.imported,
        )
        .await
    }
}

pub(super) async fn prepare_archive(
    series: &Series,
    index: i32,
    source: &str,
) -> Result<DuelArchive> {
    let configuration = &series.configuration;
    let event = escape_value(&format!(
        "Duel {} vs. {}{}",
        competitor_label(&configuration.a)?,
        competitor_label(&configuration.b)?,
        match configuration.format {
            super::DuelFormat::Match => "",
            super::DuelFormat::MoneyCubeless => " (money, cubeless)",
        },
    ));
    let a_name = format!(
        "A {} {}-ply",
        configuration.a.engine_id, configuration.a.plies
    );
    let b_name = format!(
        "B {} {}-ply",
        configuration.b.engine_id, configuration.b.plies
    );
    let swapped = configuration.mode == DiceMode::Paired && index % 2 == 1;
    let mut sgf = crate::play::named_export(source, &a_name, i32::from(swapped), &b_name);
    // Each run owns its played matches, even if a seed replay produces identical moves.
    let root = sgf.find(';').context("Missing engine duel SGF root")?;
    sgf.insert_str(
        root + 1,
        &format!("BGTDUEL[{}:{index}]EV[{event}]", series.id),
    );
    let (sgf, imported) = tokio::task::spawn_blocking(move || {
        let imported = parse_sgf(&sgf).context("Invalid engine duel SGF")?;
        Ok::<_, anyhow::Error>((sgf, imported))
    })
    .await??;
    Ok(DuelArchive {
        filename: archive_filename(series.id, index),
        sgf,
        imported,
    })
}

/// Library filename of one archived duel match or money block.
pub(super) fn archive_filename(series: Uuid, index: i32) -> String {
    format!("Engine duel {series} #{}.sgf", index + 1)
}

/// Database form of one side's cost: CPU µs, wall µs and checker turns.
fn stored_cost(side: SideCost) -> Result<(i64, i64, i32)> {
    Ok((
        i64::try_from(side.cost.cpu_us).context("Engine CPU time exceeds storage range")?,
        i64::try_from(side.cost.wall_us).context("Engine wall time exceeds storage range")?,
        side.moves,
    ))
}

fn competitor_label(side: &Competitor) -> Result<String> {
    let Some(name) = crate::engines::display_name(&side.engine_id) else {
        bail!("Unsupported saved duel engine {}", side.engine_id);
    };
    Ok(format!("{name} {}-ply", side.plies))
}

pub(super) struct MatchPlan {
    pub seed: Uuid,
    pub swapped: bool,
}

pub(super) fn match_plan(config: &SeriesConfig, index: i32) -> MatchPlan {
    let mut hash = Sha256::new();
    hash.update(dice::VERSION);
    hash.update(b"/unit/");
    hash.update(config.seed.as_bytes());
    hash.update((index / config.mode.matches_per_unit()).to_be_bytes());
    let digest: [u8; 32] = hash.finalize().into();
    let (bytes, _) = digest.split_at(16);
    let mut seed = [0; 16];
    seed.copy_from_slice(bytes);
    MatchPlan {
        seed: Uuid::from_bytes(seed),
        swapped: config.mode == DiceMode::Paired && index % 2 == 1,
    }
}
