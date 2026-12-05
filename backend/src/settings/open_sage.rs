//! NeonGammon (native) profiles: the bundled assets checked at a depth and
//! thread count. The engine needs no installation.
use super::*;
use crate::engines::{SageEngine, SageSnapshot};
use anyhow::Context as _;

/// The verified profile at `plies` on `threads`.
pub(crate) async fn verified_profile(plies: i32, threads: u32) -> anyhow::Result<SageSnapshot> {
    SageEngine::probe(plies, threads).await
}

/// Checks every NeonGammon profile the proposed settings use, and each
/// changed thread override, before they are saved.
pub(super) async fn verify_settings(
    current: &AppSettings,
    proposed: &AppSettings,
) -> anyhow::Result<()> {
    let mut profiles = Vec::new();
    for (engine, plies, threads) in [
        (
            &proposed.analysis_engine,
            proposed.analysis_plies,
            proposed.sage_analysis_threads(),
        ),
        (
            &proposed.play_engine,
            proposed.play_plies,
            proposed.sage_play_threads(),
        ),
    ] {
        if crate::engines::EngineId::parse(engine)
            .is_some_and(crate::engines::EngineId::requires_verified_profile)
        {
            profiles.push((plies, threads));
        }
    }
    // An override also applies when NeonGammon is selected later, including in duels.
    for (proposed, saved) in [
        (proposed.open_sage_threads, current.open_sage_threads),
        (
            proposed.open_sage_play_threads,
            current.open_sage_play_threads,
        ),
    ] {
        if let Some(threads) = proposed.filter(|_| proposed != saved) {
            profiles.push((
                2,
                sage_threads(Some(threads), sage_default_analysis_threads()),
            ));
        }
    }
    profiles.sort_unstable();
    profiles.dedup();
    for (plies, threads) in profiles {
        verified_profile(plies, threads)
            .await
            .context("NeonGammon (native) check failed")?;
    }
    Ok(())
}
