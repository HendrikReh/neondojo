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
            let sql = format!("EXPLAIN QUERY PLAN {}", scan_sql(true));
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
