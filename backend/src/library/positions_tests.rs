use super::actions_tests::timed;
use crate::position_browser::PositionFilterDefinition;
use serde_json::{Value, json};
use uuid::Uuid;
fn filters(fields: Value) -> PositionFilterDefinition {
    let mut definition = json!({"schema_version": 1});
    for (key, value) in fields.as_object().unwrap() {
        definition[key] = value.clone();
    }
    serde_json::from_value(definition).unwrap()
}

#[tokio::test]
#[ignore = "needs NEONDOJO_LIBRARY, a library file to clone"]
async fn browse_timings_on_a_library_file() {
    let (_folder, library, facade) = super::actions_tests::library_clone().await;
    let definitions = [
        ("default", json!({})),
        ("by loss", json!({"sort": "loss"})),
        ("by tags", json!({"sort": "tags"})),
        (
            "by decks, descending",
            json!({"sort": "decks", "direction": "desc"}),
        ),
        ("ready", json!({"analysis_state": "ready"})),
        ("text", json!({"q": "a"})),
        ("either die", json!({"die1": 6})),
        ("opening plan", json!({"game_plan": "opening"})),
    ];
    for (name, definition) in &definitions {
        let (sql, params) = crate::position_browser::browse_explain(&filters(definition.clone()));
        let plan = library
            .store()
            .read(move |db| -> anyhow::Result<Vec<String>> {
                Ok(db
                    .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
                    .query_map(rusqlite::params_from_iter(&params), |row| row.get(3))?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await
            .unwrap();
        println!("{name}:");
        for line in plan {
            println!("  plan: {line}");
        }
    }
    let time_all = async |label: &str| {
        for (name, definition) in &definitions {
            timed(
                &format!("{label}: {name}, first page"),
                facade.search_saved_positions(filters(definition.clone()), None, None, Some(50)),
            )
            .await
            .unwrap();
            timed(
                &format!("{label}: {name}, page 3 with total"),
                facade.search_saved_positions(filters(definition.clone()), None, Some(3), Some(50)),
            )
            .await
            .unwrap();
        }
    };
    type Keys = Vec<Vec<u8>>;
    // The view of primary records holds the rows the window query ranks
    // first, here on every imported record of the library.
    let (window, view) = library
        .store()
        .read(|db| -> anyhow::Result<(Keys, Keys)> {
            let ids = |sql: &str| -> anyhow::Result<Keys> {
                let started = std::time::Instant::now();
                let ids = db
                    .prepare(sql)?
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                println!("  {}: {:?}", &sql[..sql.len().min(40)], started.elapsed());
                Ok(ids)
            };
            Ok((
                ids("SELECT id FROM (SELECT id, row_number() OVER (
                         PARTITION BY match_uuid, position_uuid, game_no, source_move_no, kind
                         ORDER BY nd_analysis_has_values(data) DESC, source_ordinal, id) AS n
                     FROM imported_analyses) WHERE n = 1 ORDER BY id")?,
                ids("SELECT id FROM primary_imported_analyses ORDER BY id")?,
            ))
        })
        .await
        .unwrap();
    println!("primary imported records: {}", view.len());
    assert!(window == view, "the view differs from the window");
    time_all("as cloned").await;
    // Save every n-th position, by id, so that the browse has rows to read
    // and its first call fills in their game plans and projections.
    let wanted: i64 = std::env::var("NEONDOJO_SAVED")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(2_000);
    let saved = library
        .store()
        .write(move |tx| -> anyhow::Result<usize> {
            let positions: i64 =
                tx.query_row("SELECT count(*) FROM positions", [], |row| row.get(0))?;
            let step = (positions / wanted).max(1);
            Ok(tx.execute(
                "INSERT OR IGNORE INTO saved_positions (position_uuid, saved_at)
                 SELECT id, 0 FROM (SELECT id, row_number() OVER (ORDER BY id) AS n FROM positions)
                 WHERE n % ?1 = 0 LIMIT ?2",
                rusqlite::params![step, wanted],
            )?)
        })
        .await
        .unwrap();
    println!("saved positions: {saved}");
    timed(
        "first browse, filling in plans and projections",
        facade.search_saved_positions(
            filters(json!({"game_plan": "opening"})),
            None,
            None,
            Some(50),
        ),
    )
    .await
    .unwrap();
    time_all(&format!("{saved} saved")).await;
    let page = facade
        .search_saved_positions(filters(json!({})), None, None, Some(100))
        .await
        .unwrap();
    let ids: Vec<Uuid> = page.items.iter().map(|hit| hit.position.id).collect();
    timed("readiness of 100", facade.position_analysis_readiness(ids))
        .await
        .unwrap();
    if let Some(hit) = page.items.first() {
        timed(
            "decisions of a game",
            facade.get_move_catalog(hit.position.match_uuid, hit.position.game_no),
        )
        .await
        .unwrap();
    }
    library.close().await.unwrap();
}
