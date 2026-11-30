use super::import::parse_sgf;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

pub async fn migrate_through(pool: &PgPool, version: i64) {
    let mut migrations = sqlx::migrate!("./migrations");
    migrations
        .migrations
        .to_mut()
        .retain(|m| m.version <= version);
    migrations.run(pool).await.unwrap();
}

/// Seed the source, games and checker positions using the columns present in
/// 0095 and 0096. The current import writer requires a fully migrated library.
pub async fn insert_historical_match(pool: &PgPool, filename: &str, sgf: &str) -> Uuid {
    let source = parse_sgf(sgf).unwrap();
    let mut tx = pool.begin().await.unwrap();
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO matches(id,filename,format,sha256,white,black,match_length,position_count,
                             original,sgf,source_metadata_loaded,imported_analysis_loaded)
         VALUES(gen_random_uuid(),$1,'sgf',$2,$3,$4,$5,$6,$7,$8,true,true) RETURNING id",
    )
    .bind(filename)
    .bind(format!("{:x}", Sha256::digest(sgf.as_bytes())))
    .bind(&source.players[0])
    .bind(&source.players[1])
    .bind(source.match_length)
    .bind(source.positions.len() as i32)
    .bind(sgf.as_bytes())
    .bind(sgf)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    for g in source.games {
        sqlx::query(
            "INSERT INTO match_games(match_uuid,game_no,position_count,white_score,black_score,crawford,cube_enabled)
             VALUES($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(id)
        .bind(g.game_no)
        .bind(g.position_count)
        .bind(g.white_score)
        .bind(g.black_score)
        .bind(g.crawford)
        .bind(g.cube_enabled)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    for (ordinal, p) in source.positions.into_iter().enumerate() {
        sqlx::query(
            "INSERT INTO positions(id,match_uuid,ordinal,game_no,ply,player,dice,board,position_id,gnubg_match_id,notation)
             VALUES(gen_random_uuid(),$1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
        )
        .bind(id)
        .bind(ordinal as i32)
        .bind(p.game_no)
        .bind(p.ply)
        .bind(p.player)
        .bind(p.dice.as_slice())
        .bind(p.board)
        .bind(p.position_id)
        .bind(p.match_id)
        .bind(p.notation)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    id
}

/// Each game in these fixtures contains one opening checker decision.
pub async fn insert_opening_checker(
    pool: &PgPool,
    match_id: Uuid,
    game_no: i32,
    data: &serde_json::Value,
) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO imported_analyses(match_uuid,position_uuid,source_ordinal,game_no,source_move_no,kind,data)
         SELECT match_uuid,id,game_no-1,game_no,1,'checker',$3 FROM positions
         WHERE match_uuid=$1 AND game_no=$2 AND ply=1 RETURNING imported_analyses.id",
    )
    .bind(match_id)
    .bind(game_no)
    .bind(data)
    .fetch_one(pool)
    .await
    .unwrap()
}
