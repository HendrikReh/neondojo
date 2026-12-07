//! PostgreSQL schema migrations apply the consolidated baseline and subsequent
//! sequential migrations.
use neondojo::schema_migrations::{self, MIGRATOR};
use sqlx::PgPool;

async fn history(pool: &PgPool) -> Vec<(i64, Vec<u8>)> {
    sqlx::query_as("SELECT version, checksum FROM _sqlx_migrations ORDER BY version")
        .fetch_all(pool)
        .await
        .unwrap()
}

fn current() -> Vec<(i64, Vec<u8>)> {
    MIGRATOR
        .iter()
        .map(|m| (m.version, m.checksum.to_vec()))
        .collect()
}

#[sqlx::test(migrations = false)]
async fn new_databases_apply_the_baseline_and_later_migrations(pool: PgPool) {
    schema_migrations::run(&pool).await.unwrap();
    schema_migrations::run(&pool).await.unwrap();
    assert_eq!(history(&pool).await, current());
    let databases: i64 = sqlx::query_scalar("SELECT count(*) FROM databases")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(databases, 6);
    // New matches land in the seeded default database.
    let default_target: bool = sqlx::query_scalar(
        "SELECT (SELECT pg_get_expr(adbin, adrelid) FROM pg_attrdef
                 WHERE adrelid='matches'::regclass
                   AND adnum=(SELECT attnum FROM pg_attribute
                              WHERE attrelid='matches'::regclass AND attname='database_id'))
                = format('%L::uuid', (SELECT id FROM databases WHERE is_default))",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(default_target);
}

#[sqlx::test(migrations = false)]
async fn unknown_or_mismatched_migration_history_is_rejected_unchanged(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO _sqlx_migrations(version,description,success,checksum,execution_time)
         VALUES(9999,'unknown',true,'\\x00',1)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let with_unknown = history(&pool).await;
    assert!(schema_migrations::run(&pool).await.is_err());
    assert_eq!(history(&pool).await, with_unknown);

    sqlx::query("DELETE FROM _sqlx_migrations WHERE version=9999")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE _sqlx_migrations SET checksum='\\x00' WHERE version=1")
        .execute(&pool)
        .await
        .unwrap();
    let changed = history(&pool).await;
    assert!(schema_migrations::run(&pool).await.is_err());
    assert_eq!(history(&pool).await, changed);
}

/// Migration 0113 removes the work saved on the retired Python NeonGammon
/// (`bgsage`) and moves its settings to the native engine; other work stays.
#[sqlx::test(migrations = false)]
async fn retiring_the_python_neongammon_removes_its_work(pool: PgPool) {
    schema_migrations::run(&pool).await.unwrap();
    let id = |n: u128| uuid::Uuid::from_u128(n);
    let duels = id(5);
    for (n, filename, white, database) in [
        (1, "finished bot match.sgf".to_owned(), "A", id(1)),
        (2, "unfinished bot match.sgf".to_owned(), "A", id(1)),
        (3, format!("Engine duel {} #1.sgf", id(30)), "A", duels),
        (4, "analysed.sgf".to_owned(), "A", id(1)),
        (5, "unfinished gnubg bot match.sgf".to_owned(), "A", id(1)),
        // A duel match whose run was deleted before, and a native one.
        (
            6,
            format!("Engine duel {} #1.sgf", id(31)),
            "A bgsage 2-ply",
            duels,
        ),
        (
            7,
            format!("Engine duel {} #1.sgf", id(32)),
            "A neongammon 2-ply",
            duels,
        ),
    ] {
        sqlx::query(
            "INSERT INTO matches(id,filename,format,sha256,white,black,match_length,position_count,original,sgf,database_id)
             VALUES($1,$2,'sgf',$3,$4,'B gnubg 2-ply',3,0,''::bytea,'',$5)",
        )
        .bind(id(n))
        .bind(filename)
        .bind(format!("{n:064}"))
        .bind(white)
        .bind(database)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (job, engine) in [(10, "bgsage"), (11, "gnubg")] {
        sqlx::query(
            "INSERT INTO jobs(id,match_uuid,kind,plies,status,result,total_games,completed_games,engine_config,engine_snapshot)
             VALUES($1,$2,'match',2,'completed','{}',1,1,$3||':2',jsonb_build_object('engine_id',$3::text))",
        )
        .bind(id(job))
        .bind(id(4))
        .bind(engine)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query("INSERT INTO analysis_selections(match_id,analysis_id) VALUES($1,$2)")
        .bind(id(4))
        .bind(format!("job:{}", id(10)))
        .execute(&pool)
        .await
        .unwrap();
    for (session, engine, phase, library) in [
        (20, "bgsage", "match_over", 1),
        (21, "bgsage", "move", 2),
        (22, "gnubg", "move", 5),
    ] {
        sqlx::query(
            "INSERT INTO play_sessions(id,state,gnubg_path,sgf,native_id,library_match_id)
             VALUES($1,$2,'gnubg','','saved',$3)",
        )
        .bind(id(session))
        .bind(serde_json::json!({"phase": phase, "match_length": 3,
                                 "engine": {"id": engine, "plies": 2}}))
        .bind(id(library))
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO engine_match_runs(id,configuration,engines,dice_version,total_matches)
         VALUES($1,'{}','{\"a\":{\"engine_id\":\"gnubg\"},\"b\":{\"engine_id\":\"bgsage\"}}','v1',1)",
    )
    .bind(id(30))
    .execute(&pool)
    .await
    .unwrap();
    // A restored settings row naming the retired engine is mapped on arrival.
    sqlx::query(
        "INSERT INTO app_settings(singleton,gnubg_path,analysis_engine,play_engine)
         VALUES(true,'gnubg','bgsage','bgsage')
         ON CONFLICT(singleton) DO UPDATE SET analysis_engine='bgsage',play_engine='bgsage'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let engines: (String, String) =
        sqlx::query_as("SELECT analysis_engine,play_engine FROM app_settings")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(engines, ("neongammon".into(), "neongammon".into()));
    sqlx::query(
        "INSERT INTO configuration_profiles(id,name,name_key,configuration)
         VALUES($1,'Sage','sage','{\"analysis\":{\"engine\":\"bgsage\",\"plies\":3},\"play\":{\"engine\":\"gnubg\"}}')",
    )
    .bind(id(40))
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query("SELECT public.retire_bgsage()")
        .execute(&pool)
        .await
        .unwrap();

    async fn ids(pool: &PgPool, sql: &str) -> Vec<uuid::Uuid> {
        sqlx::query_scalar(sql).fetch_all(pool).await.unwrap()
    }
    assert_eq!(
        ids(&pool, "SELECT id FROM jobs ORDER BY id").await,
        [id(11)]
    );
    assert!(
        ids(&pool, "SELECT match_id FROM analysis_selections")
            .await
            .is_empty()
    );
    assert_eq!(
        ids(&pool, "SELECT id FROM play_sessions ORDER BY id").await,
        [id(22)]
    );
    assert!(
        ids(&pool, "SELECT id FROM engine_match_runs")
            .await
            .is_empty()
    );
    // The unfinished bot match and the duel matches go; the finished bot
    // match, the analysed match, the GNUbg session's match and the native
    // duel match stay.
    assert_eq!(
        ids(
            &pool,
            "SELECT id FROM matches WHERE filename LIKE '%.sgf' ORDER BY id"
        )
        .await,
        [id(1), id(4), id(5), id(7)]
    );
    let profile: serde_json::Value =
        sqlx::query_scalar("SELECT configuration FROM configuration_profiles WHERE id=$1")
            .bind(id(40))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(profile["analysis"]["engine"], "neongammon");
    assert_eq!(profile["play"]["engine"], "gnubg");
    let installations: Option<String> =
        sqlx::query_scalar("SELECT to_regclass('public.engine_installations')::text")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(installations, None);
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn rename_neongammon_native_label_normalizes_saved_records(pool: PgPool) {
    let run_id = uuid::Uuid::new_v4();
    let job_id = uuid::Uuid::new_v4();
    let match_id = uuid::Uuid::new_v4();
    let session_id = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO matches(id,filename,format,sha256,white,black,match_length,position_count,original,sgf,database_id)
         VALUES($1,'a.sgf','sgf',$2,'A','B',5,0,''::bytea,'',$3)",
    )
    .bind(match_id)
    .bind("0".repeat(64))
    .bind(uuid::Uuid::from_u128(1))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO benchmark_runs(id,status,started_at,finished_at,machine,engine_id,engine_name,engine_version,engine_path,plies,reference,protocol,reference_sgf,completed_games,analyzed_moves,total_elapsed_ms,average_move_ms)
         VALUES($1,'completed',now(),now(),'{}','neongammon','NeonGammon (native)','NeonGammon (native) 4.1.0; model abcd','NeonGammon (native)',2,'{}','{}','',10,460,4600.0,10.0)",
    )
    .bind(run_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO jobs(id,kind,match_uuid,plies,status,engine_config,engine_snapshot,result)
         VALUES($1,'match',$2,2,'completed','neongammon-2ply','{\"engine_id\":\"neongammon\"}','{\"engine\":\"NeonGammon (native) 4.1.0; model abcd\"}')",
    )
    .bind(job_id)
    .bind(match_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO play_sessions(id,state,gnubg_path,sgf,native_id)
         VALUES($1,'{\"engine\":{\"id\":\"neongammon\",\"version\":\"NeonGammon (native) 4.1.0\",\"plies\":2}}','gnubg','','saved')",
    )
    .bind(session_id)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query("SELECT public.rename_neongammon_native_label()")
        .execute(&pool)
        .await
        .unwrap();

    let run: (String, String, String) = sqlx::query_as(
        "SELECT engine_name, engine_version, engine_path FROM benchmark_runs WHERE id=$1",
    )
    .bind(run_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        run,
        (
            "NeonGammon".into(),
            "NeonGammon 4.1.0; model abcd".into(),
            "NeonGammon".into(),
        )
    );
    let job_engine: String = sqlx::query_scalar("SELECT result->>'engine' FROM jobs WHERE id=$1")
        .bind(job_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(job_engine, "NeonGammon 4.1.0; model abcd");
    let session_version: String =
        sqlx::query_scalar("SELECT state#>>'{engine,version}' FROM play_sessions WHERE id=$1")
            .bind(session_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(session_version, "NeonGammon 4.1.0");
}
