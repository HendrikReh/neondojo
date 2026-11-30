//! Seed the match, game and position rows used by the 0095/0096 upgrade tests.
//! These schemas predate games_cataloged and the persisted rollout rules.
use super::import::parse_sgf;
use sqlx::PgPool;
use uuid::Uuid;

pub async fn insert(pool: &PgPool, filename: &str, sgf: &str) -> Uuid {
    let source = parse_sgf(sgf).unwrap();
    let mut tx = pool.begin().await.unwrap();
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO matches(id,filename,format,sha256,white,black,match_length,
                             position_count,original,sgf,source_metadata_loaded)
         VALUES(gen_random_uuid(),$1,'sgf',encode(sha256($2),'hex'),$3,$4,$5,$6,$2,$7,true) RETURNING id",
    )
    .bind(filename)
    .bind(sgf.as_bytes())
    .bind(&source.players[0])
    .bind(&source.players[1])
    .bind(source.match_length)
    .bind(source.positions.len() as i32)
    .bind(sgf)
    .fetch_one(&mut *tx)
    .await
    .unwrap();

    for game in source.games {
        sqlx::query(
            "INSERT INTO match_games(match_uuid,game_no,position_count,white_score,black_score,
                                     crawford,cube_enabled)
             VALUES($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(id)
        .bind(game.game_no)
        .bind(game.position_count)
        .bind(game.white_score)
        .bind(game.black_score)
        .bind(game.crawford)
        .bind(game.cube_enabled)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    for (ordinal, position) in source.positions.into_iter().enumerate() {
        sqlx::query(
            "INSERT INTO positions(id,match_uuid,ordinal,game_no,ply,player,dice,board,
                                   position_id,gnubg_match_id,notation)
             VALUES(gen_random_uuid(),$1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
        )
        .bind(id)
        .bind(ordinal as i32)
        .bind(position.game_no)
        .bind(position.ply)
        .bind(position.player)
        .bind(position.dice.as_slice())
        .bind(position.board)
        .bind(position.position_id)
        .bind(position.match_id)
        .bind(position.notation)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    id
}
