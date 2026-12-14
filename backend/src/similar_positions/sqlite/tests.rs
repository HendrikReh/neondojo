use super::*;
use crate::{
    backgammon::ids,
    library::test_support::{MISSING_GNUBG, OnLibrary},
};
use std::path::Path;

#[tokio::test]
async fn nearest_occurrences_respect_dice_score_cube_and_source_filters() {
    let app = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let import = async |name| {
        app.facade
            .import_match_path(&fixtures.join(name), None)
            .await
            .unwrap()
            .r#match
    };
    let origin = import("WC2014.xg").await;
    let other = import("WC2014.gnubg.sgf").await;
    let length = origin.match_length;
    let other_length = other.match_length;
    let [same, wrong_dice, wrong_score, wrong_cube, same_match] =
        [1, 2, 3, 4, 5].map(Uuid::from_u128);
    let target = app
        .store()
        .write(move |tx| -> Result<Uuid, DomainError> {
            assert_eq!(
                length, other_length,
                "a score match needs equal match lengths"
            );
            let (target, player, dice): (Id, i32, [i32; 2]) = tx.query_row(
                "SELECT id, player, die1, die2 FROM positions WHERE match_uuid = ?1
                 ORDER BY ordinal LIMIT 1",
                [Id(origin.id)],
                |row| Ok((row.get(0)?, row.get(1)?, [row.get(2)?, row.get(3)?])),
            )?;
            let reversed = [dice[1], dice[0]];
            assert_ne!(dice, reversed);
            for (id, match_id, dice, scores, cube, owner) in [
                (same, other.id, reversed, [0, 0], 1, 3),
                (wrong_dice, other.id, [1, 1], [0, 0], 1, 3),
                (wrong_score, other.id, dice, [1, 0], 1, 3),
                (wrong_cube, other.id, dice, [0, 0], 2, player),
                (same_match, origin.id, dice, [0, 0], 1, 3),
            ] {
                let state = ids::match_id(length, scores, cube, owner, false, false, player, dice);
                tx.execute(
                    "INSERT INTO positions (id, match_uuid, ordinal, game_no, ply, player,
                         die1, die2, board, position_id, gnubg_match_id, notation)
                     SELECT ?1, ?2, ?3, 1, p.ply, p.player, ?4, ?5, p.board, p.position_id, ?6,
                         p.notation FROM positions p WHERE p.id = ?7",
                    params![
                        Id(id),
                        Id(match_id),
                        10_000 + id.as_u128() as i32,
                        dice[0],
                        dice[1],
                        state,
                        target
                    ],
                )?;
            }
            Ok(target.0)
        })
        .await
        .unwrap();
    let plan = app
        .store()
        .read(move |db| -> anyhow::Result<Vec<String>> {
            // Both sides have 167 pips in the opening position.
            let sql = format!("EXPLAIN QUERY PLAN {}", candidate_sql(true, false));
            Ok(db
                .prepare(&sql)?
                .query_map(
                    params![
                        Id(target),
                        false,
                        Id(origin.id),
                        None::<String>,
                        false,
                        false,
                        false,
                        8,
                        167,
                        167
                    ],
                    |row| row.get(3),
                )?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
        .unwrap();
    assert!(
        plan.iter()
            .any(|step| step.contains("USING INDEX positions_similar_pips_idx")),
        "{plan:?}"
    );

    let candidates = [same, wrong_dice, wrong_score, wrong_cube, same_match];
    for (include_current_match, same_dice, same_score, same_cube, expected) in [
        (
            false,
            false,
            false,
            false,
            vec![same, wrong_dice, wrong_score, wrong_cube],
        ),
        (true, false, false, false, candidates.to_vec()),
        (
            false,
            true,
            false,
            false,
            vec![same, wrong_score, wrong_cube],
        ),
        (
            false,
            false,
            true,
            false,
            vec![same, wrong_dice, wrong_cube],
        ),
        (
            false,
            false,
            false,
            true,
            vec![same, wrong_dice, wrong_score],
        ),
        (false, true, true, true, vec![same]),
    ] {
        let found = app
            .facade
            .find_similar_positions(
                target,
                SimilarQuery {
                    include_current_match,
                    same_dice,
                    same_score,
                    same_cube,
                },
            )
            .await
            .unwrap();
        assert!(found.items.iter().all(|hit| hit.position.id != target));
        let fixture_hits = found
            .items
            .iter()
            .filter(|hit| candidates.contains(&hit.position.id))
            .map(|hit| {
                assert_eq!(hit.distance, 0);
                assert!(hit.equity_loss.is_none());
                hit.position.id
            })
            .collect::<Vec<_>>();
        assert_eq!(fixture_hits, expected);
    }
    app.close().await;
}

#[tokio::test]
async fn exact_openings_have_stable_pages_and_rank_before_other_boards() -> anyhow::Result<()> {
    let app = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg");
    app.facade.import_match_path(&path, None).await?;
    let pid = ids::position_id(&crate::backgammon::initial_board(), 0);
    let source = app
        .facade
        .similar_occurrences(pid.clone(), None, None)
        .await?
        .items[0]
        .0
        .id;
    let plan = app
        .store()
        .read(|db| -> anyhow::Result<Vec<String>> {
            let sql = format!("EXPLAIN QUERY PLAN {}", ranked_sql());
            Ok(db
                .prepare(&sql)?
                .query_map(["[]"], |row| row.get(3))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await?;
    assert!(
        plan.iter().any(|step| step.starts_with("SEARCH matched ")),
        "Expected a position lookup per ranked ID, got {plan:?}"
    );
    app.store()
        .write(move |tx| -> anyhow::Result<()> {
            for i in 1..=60 {
                tx.execute(
                    "INSERT INTO positions (id, match_uuid, ordinal, game_no, ply, player,
                         die1, die2, board, position_id, gnubg_match_id, notation)
                     SELECT ?1, match_uuid, ?2, game_no, ply, player,
                         die1, die2, board, position_id, gnubg_match_id, notation
                     FROM positions WHERE id = ?3",
                    params![Id(Uuid::from_u128(i)), 10_000 + i as i64, Id(source)],
                )?;
            }
            Ok(())
        })
        .await?;
    let first = app
        .facade
        .similar_occurrences(pid.clone(), None, None)
        .await?;
    assert_eq!(first.next, Some(Uuid::from_u128(20)));
    let second = app
        .facade
        .similar_occurrences(pid, None, first.next)
        .await?;
    assert_eq!(second.items[0].0.id, Uuid::from_u128(21));
    let query = || SimilarQuery {
        include_current_match: true,
        same_dice: true,
        same_score: true,
        same_cube: true,
    };
    let setup = app.facade.position_setup(source).await?;
    for results in [
        app.facade.find_similar_positions(source, query()).await?,
        app.facade.find_similar_setup(setup, query()).await?,
    ] {
        assert_eq!(results.items.len(), 50);
        for (i, hit) in results.items.iter().enumerate() {
            assert_eq!(hit.position.id, Uuid::from_u128(i as u128 + 1));
            assert_eq!(hit.distance, 0);
        }
    }
    let excluded = app
        .facade
        .find_similar_positions(source, SimilarQuery::default())
        .await?;
    assert!(excluded.items.is_empty());
    app.close().await;
    Ok(())
}

/// Exercise duplicate-heavy openings at the actual database boundary. Repeated
/// public positions deliberately stress distance ties, not engine throughput.
#[tokio::test]
#[ignore = "generates a disposable library with one million positions"]
async fn positions_scale_benchmark() -> anyhow::Result<()> {
    use std::time::Instant;
    let app = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg");
    app.facade.import_match_path(&path, None).await?;
    let pid = ids::position_id(&crate::backgammon::initial_board(), 0);
    let target = app
        .facade
        .similar_occurrences(pid.clone(), None, None)
        .await?
        .items[0]
        .0
        .id;
    for size in [50_000, 250_000, 1_000_000] {
        app.store()
            .write(move |tx| -> anyhow::Result<()> {
                let count: i64 =
                    tx.query_row("SELECT count(*) FROM positions", [], |row| row.get(0))?;
                let limit = i64::from(size) - count;
                let added = tx.execute(
                    "WITH RECURSIVE copies(i) AS (
                         SELECT 0 UNION ALL SELECT i+1 FROM copies WHERE i < ?1
                     ), seed AS MATERIALIZED (
                         SELECT * FROM positions WHERE ordinal < 10000 ORDER BY ordinal
                     )
                     INSERT INTO positions (id, match_uuid, ordinal, game_no, ply, player,
                         die1, die2, board, position_id, gnubg_match_id, notation)
                     SELECT randomblob(16), match_uuid, ?2+10000+row_number() OVER (),
                         game_no, ply, player, die1, die2, board, position_id, gnubg_match_id, notation
                     FROM copies CROSS JOIN seed LIMIT ?1",
                    params![limit, count],
                )?;
                assert_eq!(added as i64, limit);
                Ok(())
            })
            .await?;
        for mode in ["picker", "similar", "restricted"] {
            let mut timings = Vec::new();
            for _ in 0..6 {
                let now = Instant::now();
                match mode {
                    "picker" => {
                        let page = app
                            .facade
                            .similar_occurrences(pid.clone(), None, None)
                            .await?;
                        assert_eq!(page.items.len(), 20);
                        assert!(page.next.is_some());
                    }
                    _ => {
                        let restrict = mode == "restricted";
                        let hits = app
                            .facade
                            .find_similar_positions(
                                target,
                                SimilarQuery {
                                    include_current_match: true,
                                    same_score: restrict,
                                    same_dice: restrict,
                                    same_cube: restrict,
                                },
                            )
                            .await?;
                        assert!(!hits.items.is_empty());
                    }
                }
                timings.push(now.elapsed());
            }
            let first = timings.remove(0);
            timings.sort_unstable();
            eprintln!("{size} {mode} first={first:?} warm median={:?}", timings[2]);
        }
    }
    app.close().await;
    Ok(())
}
