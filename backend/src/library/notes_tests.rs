//! Notes, bookmarks and saved position filters on a library transferred from
//! PostgreSQL, compared with PostgreSQL: the answers of every call and the
//! rows they leave behind.
//!
//! The seed adds to the browse seed notes on a game, on a checker move and on
//! a cube move, and turns `WC2014.xg` into a match imported before the
//! library kept move and analysis catalogs: bookmarking one of its positions
//! catalogs it first. Its running competition blocks the notes of its games.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres, timed},
    browse_tests::{SOURCES, Seeded, seed},
    parity::{self, MISSING_GNUBG, Transcript},
};
use crate::{
    annotations::{AnnotationKind, AnnotationUpdate, SearchQuery, TagQuery},
    databases::DatabaseWrite,
    facade::BackendFacade,
    position_browser::{CreatePositionFilter, PositionFilterDefinition, UpdatePositionFilter},
};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

const GNUBG: &str = "WC2014.gnubg.sgf";
const XG: &str = "WC2014.xg";

/// Rows the scenario reads or writes, found on PostgreSQL before the
/// transfer, which keeps their ids.
struct Targets {
    gnubg: Uuid,
    tutorial: Uuid,
    unnoted: Uuid,
    xg: Uuid,
    game: Uuid,
    checker_move: Uuid,
    cube_move: Uuid,
    /// A position of another match with an imported checker analysis.
    analysed: Uuid,
    /// A position of the legacy `XG` that will have one once catalogued.
    legacy: Uuid,
    /// A position without imported analysis whose game plan differs by
    /// side, so the plan stored for it shows whose turn was classified.
    plain: Uuid,
    /// A match without a note, noted once and never edited.
    fresh: Uuid,
}

/// The first position without imported analysis, outside the legacy match,
/// whose game plans for White and Black differ.
async fn plain_position(pool: &PgPool) -> Uuid {
    let rows: Vec<(Uuid, Vec<i32>)> = sqlx::query_as(&format!(
        "SELECT p.id, p.board FROM positions p JOIN matches m ON m.id = p.match_uuid
         WHERE m.filename <> '{XG}'
             AND NOT EXISTS (SELECT 1 FROM imported_analyses a WHERE a.position_uuid = p.id)
         ORDER BY m.filename, p.ordinal"
    ))
    .fetch_all(pool)
    .await
    .unwrap();
    rows.into_iter()
        .find(|(_, board)| {
            crate::game_plan::classify_for_player(board, 0)
                != crate::game_plan::classify_for_player(board, 1)
        })
        .expect("a position whose game plans differ by side")
        .0
}

async fn id(pool: &PgPool, sql: &str) -> Uuid {
    sqlx::query_scalar(sql)
        .fetch_one(pool)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
}

/// What the notes need beyond the browse seed.
async fn seed_notes(pool: &PgPool) -> Targets {
    let match_id = |name: &str| format!("SELECT id FROM matches WHERE filename = '{name}'");
    let by_name = |name: &str| format!("({})", match_id(name));
    let targets = Targets {
        gnubg: id(pool, &match_id(GNUBG)).await,
        tutorial: id(pool, &match_id("tutorial.bgf")).await,
        unnoted: id(pool, &match_id("game-results-match.sgf")).await,
        xg: id(pool, &match_id(XG)).await,
        game: id(
            pool,
            &format!(
                "SELECT id FROM match_games WHERE match_uuid = {} AND game_no = 1",
                by_name(GNUBG)
            ),
        )
        .await,
        checker_move: id(
            pool,
            &format!(
                "SELECT id FROM match_moves WHERE match_uuid = {} AND kind = 'checker'
                     AND position_uuid IS NOT NULL ORDER BY game_no, move_no LIMIT 1",
                by_name(GNUBG)
            ),
        )
        .await,
        cube_move: id(
            pool,
            &format!(
                "SELECT id FROM match_moves WHERE match_uuid = {} AND kind <> 'checker'
                 ORDER BY game_no, move_no LIMIT 1",
                by_name(GNUBG)
            ),
        )
        .await,
        analysed: id(
            pool,
            &format!(
                "SELECT a.position_uuid FROM imported_analyses a JOIN matches m ON m.id = a.match_uuid
                 WHERE m.filename <> '{XG}' AND a.kind = 'checker' AND a.position_uuid IS NOT NULL
                 ORDER BY m.filename, a.source_ordinal DESC LIMIT 1"
            ),
        )
        .await,
        legacy: id(
            pool,
            &format!(
                "SELECT position_uuid FROM imported_analyses WHERE match_uuid = {}
                     AND kind = 'checker' AND position_uuid IS NOT NULL
                 ORDER BY source_ordinal LIMIT 1",
                by_name(XG)
            ),
        )
        .await,
        plain: plain_position(pool).await,
        fresh: id(
            pool,
            "SELECT m.id FROM matches m WHERE m.filename NOT IN
                     ('game-results-match.sgf', 'hedgehog-cdf-analyzed.ogxm')
                 AND NOT EXISTS (SELECT 1 FROM annotations a WHERE a.match_uuid = m.id)
             ORDER BY m.filename LIMIT 1",
        )
        .await,
    };
    let statements = [
        format!(
            "INSERT INTO annotations (id, game_uuid, tags, comment, version)
             VALUES (gen_random_uuid(), '{}', ARRAY['plan', 'race'], 'Long race ahead', 3)",
            targets.game
        ),
        format!(
            "INSERT INTO annotations (id, move_uuid, tags, comment, version)
             VALUES (gen_random_uuid(), '{}', ARRAY['cube'], 'Doubled too late', 1)",
            targets.cube_move
        ),
        // A note PostgreSQL stored on a checker move before checker notes
        // moved to their position.
        format!(
            "INSERT INTO annotations (id, move_uuid, tags, comment, version)
             VALUES (gen_random_uuid(), '{}', ARRAY[]::text[], 'Old move note', 1)",
            targets.checker_move
        ),
        // A note longer than a search excerpt.
        format!(
            "INSERT INTO annotations (id, match_uuid, tags, comment, version)
             VALUES (gen_random_uuid(), {}, ARRAY['long'], repeat('Long note ', 40), 1)",
            by_name("hedgehog-cdf-analyzed.ogxm")
        ),
        // A tag outside Events.
        format!(
            "INSERT INTO annotations (id, position_uuid, tags, comment, version)
             SELECT gen_random_uuid(), id, ARRAY['rollout'], 'Roll it out', 1 FROM positions
             WHERE match_uuid = {} ORDER BY ordinal LIMIT 1",
            by_name("xg-rollout.xg")
        ),
        // Imported before the library kept move and analysis catalogs.
        format!(
            "DELETE FROM match_moves WHERE match_uuid = '{}'",
            targets.xg
        ),
        format!(
            "DELETE FROM imported_analyses WHERE match_uuid = '{}'",
            targets.xg
        ),
        format!(
            "UPDATE matches SET moves_cataloged = false, imported_analysis_loaded = false
             WHERE id = '{}'",
            targets.xg
        ),
    ];
    for statement in statements {
        sqlx::query(&statement)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
    targets
}

fn update(tags: &[&str], comment: &str, expected_version: i64) -> AnnotationUpdate {
    AnnotationUpdate {
        tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
        comment: comment.into(),
        expected_version,
    }
}

fn definition(database_id: Option<Uuid>, tag: Option<&str>) -> PositionFilterDefinition {
    PositionFilterDefinition {
        database_id,
        tag: tag.map(str::to_owned),
        ..Default::default()
    }
}

fn filter(name: &str, definition: PositionFilterDefinition) -> CreatePositionFilter {
    CreatePositionFilter {
        name: name.into(),
        definition,
    }
}

async fn notes(facade: &BackendFacade, t: &mut Transcript, seeded: &Seeded, ids: &Targets) {
    use AnnotationKind::{Game, Match, Move, Position};
    let unknown = Uuid::from_u128(0xdead);

    // Reading: a stored note, none yet, a checker move's note is its
    // position's, a cube move keeps its own, missing targets.
    for (name, kind, id) in [
        ("match note", Match, ids.tutorial),
        ("match without a note", Match, ids.unnoted),
        ("game note", Game, ids.game),
        ("checker move note", Move, ids.checker_move),
        ("cube move note", Move, ids.cube_move),
        ("position note", Position, ids.plain),
        ("missing match", Match, unknown),
        ("missing move", Move, unknown),
    ] {
        t.step(name, facade.get_annotations(kind, id).await).ok();
    }

    // Saving: create, edit, stale versions, a checker move, refusals.
    let saved = [
        (
            "new match note",
            Match,
            ids.unnoted,
            update(
                &["  Opening  Plan ", "opening plan", "Über", ""],
                "Erster Eindruck",
                0,
            ),
        ),
        (
            "edit match note",
            Match,
            ids.unnoted,
            update(&["endgame"], "Second thought", 1),
        ),
        (
            "stale match note",
            Match,
            ids.unnoted,
            update(&[], "Lost", 1),
        ),
        (
            "create over a note",
            Match,
            ids.unnoted,
            update(&[], "Twice", 0),
        ),
        (
            "edit game note",
            Game,
            ids.game,
            update(&["plan"], "Race, then bear off", 3),
        ),
        (
            "note through a checker move",
            Move,
            ids.checker_move,
            update(&["Move"], "Hit loose", 0),
        ),
        (
            "edit through a checker move",
            Move,
            ids.checker_move,
            update(&["move"], "Hit loose instead", 1),
        ),
        (
            "edit cube move note",
            Move,
            ids.cube_move,
            update(&["cube", "pass"], "Take", 1),
        ),
        (
            "note on a legacy match",
            Match,
            ids.xg,
            update(&["Legacy"], "", 2),
        ),
        (
            "control character",
            Match,
            ids.unnoted,
            update(&[], "bell\u{7}", 2),
        ),
        (
            "tag too long",
            Match,
            ids.unnoted,
            update(&[&"x".repeat(65)], "", 2),
        ),
        (
            "note kept as created",
            Match,
            ids.fresh,
            update(&["Kept"], "Écrit une fois", 0),
        ),
        ("negative version", Match, ids.unnoted, update(&[], "", -1)),
        ("missing target", Position, unknown, update(&[], "", 0)),
    ];
    for (name, kind, id, update) in saved {
        t.step(name, facade.save_annotations(kind, id, update).await)
            .ok();
    }

    // Search: text, tags, kinds, collections, cursors, pages, refusals.
    let search = |q: Option<&str>, tag: Option<&str>| SearchQuery {
        q: q.map(str::to_owned),
        tag: tag.map(str::to_owned),
        ..Default::default()
    };
    let searches = [
        ("search text", search(Some("note"), None)),
        ("search umlaut", search(Some("FRÜH"), None)),
        ("search percent", search(Some("50%"), None)),
        ("search underscore", search(Some("me_"), None)),
        ("search tag", search(None, Some("  BLUNDER "))),
        (
            "search text and tag",
            search(Some("position"), Some("blunder")),
        ),
        (
            "search kind",
            SearchQuery {
                kind: Some(Game),
                ..search(Some("race"), None)
            },
        ),
        (
            "search collection",
            SearchQuery {
                database_id: Some(seeded.events),
                ..search(None, Some("blunder"))
            },
        ),
        (
            "search page 1",
            SearchQuery {
                page: Some(1),
                limit: Some(1),
                ..search(Some(" NOTE "), None)
            },
        ),
        (
            "search page 2",
            SearchQuery {
                page: Some(2),
                limit: Some(1),
                ..search(Some(" NOTE "), None)
            },
        ),
        (
            "search page past the end",
            SearchQuery {
                page: Some(40),
                limit: Some(1),
                ..search(Some(" NOTE "), None)
            },
        ),
        ("search too short", search(Some("ab"), None)),
        ("search nothing", search(Some("   "), Some(""))),
        (
            "search page and cursor",
            SearchQuery {
                page: Some(1),
                after: Some(unknown),
                ..search(Some("note"), None)
            },
        ),
        (
            "search limit",
            SearchQuery {
                limit: Some(101),
                ..search(Some("note"), None)
            },
        ),
    ];
    for (name, query) in searches {
        t.step(name, facade.search_annotations(query).await).ok();
    }
    let mut after = None;
    for step in 0..20 {
        assert!(step < 19, "the note cursor does not advance");
        let query = SearchQuery {
            after,
            limit: Some(1),
            ..search(Some(" NOTE "), None)
        };
        let page = t
            .step(
                &format!("search cursor {step}"),
                facade.search_annotations(query).await,
            )
            .unwrap();
        after = page.next_cursor;
        if after.is_none() {
            break;
        }
    }

    for (name, q, database_id, limit) in [
        ("all tags", None, None, None),
        ("tags with o", Some("O"), None, None),
        ("tags in Events", None, Some(seeded.events), None),
        ("first tag", None, None, Some(1)),
        ("tag limit", None, None, Some(0)),
        ("tag control character", Some("\u{7}"), None, None),
    ] {
        let query = TagQuery {
            q: q.map(str::to_owned),
            limit,
            database_id,
        };
        t.step(name, facade.list_tags(query).await).ok();
    }

    for (name, match_id, game_no) in [
        ("game notes", ids.gnubg, 1),
        ("notes of a game without notes", ids.gnubg, 2),
        ("notes of a missing game", ids.gnubg, 99),
        ("notes of game zero", ids.gnubg, 0),
        ("notes of a running competition", ids.xg, 1),
    ] {
        t.step(name, facade.game_move_annotations(match_id, game_no).await)
            .ok();
    }

    // Bookmarks: save twice, a legacy source, remove, refusals.
    for (name, id) in [
        ("bookmark state", ids.analysed),
        ("bookmark", ids.analysed),
        ("bookmark again", ids.analysed),
        ("bookmark a position without analysis", ids.plain),
        ("bookmark in a legacy match", ids.legacy),
        ("bookmark a missing position", unknown),
    ] {
        let outcome = if name == "bookmark state" {
            facade.get_position_bookmark(id).await
        } else {
            facade.bookmark_position(id).await
        };
        t.step(name, outcome).ok();
    }
    // A repeated save keeps the time of the first.
    let first = facade.get_position_bookmark(ids.analysed).await.unwrap();
    let again = facade.bookmark_position(ids.analysed).await.unwrap();
    t.step(
        "a repeated bookmark keeps its time",
        Ok(first.saved_at.is_some() && first.saved_at == again.saved_at),
    )
    .unwrap();
    t.step("legacy notes", facade.get_annotations(Match, ids.xg).await)
        .ok();
    t.step(
        "read the bookmark",
        facade.get_position_bookmark(ids.plain).await,
    )
    .ok();
    t.step(
        "remove a bookmark",
        facade.unbookmark_position(ids.plain).await,
    )
    .ok();
    t.step(
        "remove it again",
        facade.unbookmark_position(ids.plain).await,
    )
    .ok();
    t.step(
        "remove a missing bookmark",
        facade.unbookmark_position(unknown).await,
    )
    .ok();
    t.step(
        "bookmark it once more",
        facade.bookmark_position(ids.plain).await,
    )
    .ok();
    for (name, positions) in [
        ("remove none", vec![]),
        ("remove too many", (0..201).map(Uuid::from_u128).collect()),
        (
            "remove two and a missing one",
            vec![ids.plain, ids.analysed, ids.plain, unknown],
        ),
    ] {
        t.step(name, facade.batch_remove_bookmarks(positions).await)
            .ok();
    }

    // Saved filters: names, versions, collections, a deleted collection.
    t.step("no filters", facade.list_saved_searches().await)
        .ok();
    let gone = facade
        .create_database(DatabaseWrite {
            name: "Gone".into(),
            description: String::new(),
            version: None,
        })
        .await
        .unwrap();
    let mut created = Vec::new();
    for (name, input) in [
        (
            "filter Zeta",
            filter("Zeta", definition(None, Some("blunder"))),
        ),
        (
            "filter alpha",
            filter("  alpha ", definition(Some(seeded.events), None)),
        ),
        (
            "filter Beta",
            filter("Beta", definition(Some(gone.id), None)),
        ),
        ("filter same name", filter("ZETA", definition(None, None))),
        (
            "filter missing collection",
            filter("Lost", definition(Some(unknown), None)),
        ),
        (
            "filter saved positions",
            filter("Hidden", definition(Some(Uuid::from_u128(2)), None)),
        ),
        ("filter empty name", filter("  ", definition(None, None))),
    ] {
        if let Ok(saved) = t.step(name, facade.save_position_search(input).await) {
            created.push(saved.id);
        }
    }
    let [zeta, alpha, _beta] = created[..] else {
        panic!("three filters: {created:?}");
    };
    facade
        .delete_database(gone.id, gone.version, false)
        .await
        .unwrap();
    t.step("filters", facade.list_saved_searches().await).ok();
    let rename = |name: &str, expected_version: i64| UpdatePositionFilter {
        name: name.into(),
        definition: definition(None, Some("cube")),
        expected_version,
    };
    for (name, id, input) in [
        ("rename a filter", zeta, rename("Omega", 1)),
        (
            "rename to a missing collection",
            zeta,
            UpdatePositionFilter {
                definition: definition(Some(unknown), None),
                ..rename("Omega", 2)
            },
        ),
        ("rename with a stale version", zeta, rename("Psi", 1)),
        ("rename to a taken name", zeta, rename("ALPHA", 2)),
        ("rename a missing filter", unknown, rename("Psi", 1)),
        ("rename with version zero", zeta, rename("Psi", 0)),
    ] {
        t.step(name, facade.update_saved_search(id, input).await)
            .ok();
    }
    for (name, id, version) in [
        ("delete with a stale version", alpha, 2),
        ("delete a filter", alpha, 1),
        ("delete it again", alpha, 1),
        ("delete with version zero", zeta, 0),
    ] {
        t.step(name, facade.delete_saved_search(id, version).await)
            .ok();
    }
    t.step("remaining filters", facade.list_saved_searches().await)
        .ok();
}

/// Rows the scenario writes: PostgreSQL and SQLite forms.
const TABLES: [(&str, &str, &str); 8] = [
    (
        "notes",
        "SELECT json_build_array(o.match_no, a.target_kind,
             coalesce(p.ordinal, g.game_no, mv.game_no * 1000 + mv.move_no, -1), a.id::text,
             a.target_id::text, to_json(a.tags), a.comment, a.version, a.search_text)::text
         FROM annotations a LEFT JOIN positions p ON p.id = a.position_uuid
         LEFT JOIN match_games g ON g.id = a.game_uuid LEFT JOIN match_moves mv ON mv.id = a.move_uuid
         JOIN matches o ON o.id = coalesce(a.match_uuid, p.match_uuid, g.match_uuid, mv.match_uuid)
         ORDER BY o.match_no, a.target_kind,
             coalesce(p.ordinal, g.game_no, mv.game_no * 1000 + mv.move_no, -1)",
        "SELECT json_array(o.match_no, a.target_kind,
             coalesce(p.ordinal, g.game_no, mv.game_no * 1000 + mv.move_no, -1), nd_uuid(a.id),
             nd_uuid(a.target_id), json(a.tags), a.comment, a.version, a.search_text)
         FROM annotations a LEFT JOIN positions p ON p.id = a.position_uuid
         LEFT JOIN match_games g ON g.id = a.game_uuid LEFT JOIN match_moves mv ON mv.id = a.move_uuid
         JOIN matches o ON o.id = coalesce(a.match_uuid, p.match_uuid, g.match_uuid, mv.match_uuid)
         ORDER BY o.match_no, a.target_kind,
             coalesce(p.ordinal, g.game_no, mv.game_no * 1000 + mv.move_no, -1)",
    ),
    (
        "saved positions",
        "SELECT json_build_array(m.match_no, p.ordinal, s.position_uuid::text)::text
         FROM saved_positions s JOIN positions p ON p.id = s.position_uuid
         JOIN matches m ON m.id = p.match_uuid ORDER BY m.match_no, p.ordinal",
        "SELECT json_array(m.match_no, p.ordinal, nd_uuid(s.position_uuid))
         FROM saved_positions s JOIN positions p ON p.id = s.position_uuid
         JOIN matches m ON m.id = p.match_uuid ORDER BY m.match_no, p.ordinal",
    ),
    (
        "game plans",
        "SELECT json_build_array(m.match_no, p.ordinal, c.classifier, c.game_plan)::text
         FROM position_game_plans c JOIN positions p ON p.id = c.position_uuid
         JOIN matches m ON m.id = p.match_uuid ORDER BY m.match_no, p.ordinal, c.classifier",
        "SELECT json_array(m.match_no, p.ordinal, c.classifier, c.game_plan)
         FROM position_game_plans c JOIN positions p ON p.id = c.position_uuid
         JOIN matches m ON m.id = p.match_uuid ORDER BY m.match_no, p.ordinal, c.classifier",
    ),
    (
        "imported analysis projections",
        "SELECT json_build_array(m.match_no, a.source_ordinal, c.revision, c.source_revision,
             c.projection)::text
         FROM imported_analysis_projections c JOIN imported_analyses a ON a.id = c.imported_analysis_id
         JOIN matches m ON m.id = a.match_uuid ORDER BY m.match_no, a.source_ordinal",
        "SELECT json_array(m.match_no, a.source_ordinal, c.revision, c.source_revision,
             json(c.projection))
         FROM imported_analysis_projections c JOIN imported_analyses a ON a.id = c.imported_analysis_id
         JOIN matches m ON m.id = a.match_uuid ORDER BY m.match_no, a.source_ordinal",
    ),
    (
        "catalogs",
        "SELECT json_build_array(m.match_no, m.moves_cataloged, m.imported_analysis_loaded,
             m.games_cataloged, (SELECT count(*) FROM match_games g WHERE g.match_uuid = m.id),
             (SELECT count(*) FROM match_moves v WHERE v.match_uuid = m.id),
             (SELECT count(*) FROM imported_analyses a WHERE a.match_uuid = m.id))::text
         FROM matches m ORDER BY m.match_no",
        "SELECT json_array(m.match_no, json(iif(m.moves_cataloged, 'true', 'false')),
             json(iif(m.imported_analysis_loaded, 'true', 'false')),
             json(iif(m.games_cataloged, 'true', 'false')),
             (SELECT count(*) FROM match_games g WHERE g.match_uuid = m.id),
             (SELECT count(*) FROM match_moves v WHERE v.match_uuid = m.id),
             (SELECT count(*) FROM imported_analyses a WHERE a.match_uuid = m.id))
         FROM matches m ORDER BY m.match_no",
    ),
    (
        "catalogued moves",
        "SELECT json_build_array(m.match_no, v.game_no, v.move_no, v.kind, v.player, v.notation,
             p.ordinal, v.dice, v.position_id, v.gnubg_match_id)::text
         FROM match_moves v JOIN matches m ON m.id = v.match_uuid
         LEFT JOIN positions p ON p.id = v.position_uuid
         WHERE m.filename = 'WC2014.xg' ORDER BY v.game_no, v.move_no",
        "SELECT json_array(m.match_no, v.game_no, v.move_no, v.kind, v.player, v.notation,
             p.ordinal, json_array(v.die1, v.die2), v.position_id, v.gnubg_match_id)
         FROM match_moves v JOIN matches m ON m.id = v.match_uuid
         LEFT JOIN positions p ON p.id = v.position_uuid
         WHERE m.filename = 'WC2014.xg' ORDER BY v.game_no, v.move_no",
    ),
    (
        "catalogued analyses",
        "SELECT json_build_array(m.match_no, a.source_ordinal, p.ordinal, a.game_no,
             a.source_move_no, a.kind, a.data)::text
         FROM imported_analyses a JOIN matches m ON m.id = a.match_uuid
         LEFT JOIN positions p ON p.id = a.position_uuid
         WHERE m.filename = 'WC2014.xg' ORDER BY a.source_ordinal",
        "SELECT json_array(m.match_no, a.source_ordinal, p.ordinal, a.game_no,
             a.source_move_no, a.kind, json(a.data))
         FROM imported_analyses a JOIN matches m ON m.id = a.match_uuid
         LEFT JOIN positions p ON p.id = a.position_uuid
         WHERE m.filename = 'WC2014.xg' ORDER BY a.source_ordinal",
    ),
    (
        "position filters",
        "SELECT json_build_array(f.name, f.definition, f.version, f.id::text,
             f.created_at = f.updated_at)::text
         FROM position_filters f ORDER BY f.name",
        "SELECT json_array(f.name, json(f.definition), f.version, nd_uuid(f.id),
             json(iif(f.created_at = f.updated_at, 'true', 'false')))
         FROM position_filters f ORDER BY f.name",
    ),
];

/// Imported analysis revisions: which matches have one the scenario wrote.
const REVISIONS: (&str, &str) = (
    "SELECT json_build_array(m.match_no, r.revision)::text
     FROM imported_analysis_revisions r JOIN matches m ON m.id = r.match_id ORDER BY m.match_no",
    "SELECT json_array(m.match_no, r.revision)
     FROM imported_analysis_revisions r JOIN matches m ON m.id = r.match_id ORDER BY m.match_no",
);

/// The match numbers whose revision token is not one of `before`.
fn revised(rows: &[Value], before: &[Value]) -> Vec<Value> {
    rows.iter()
        .filter(|row| !before.contains(row))
        .map(|row| row[0].clone())
        .collect()
}

/// The scenario left rows of each kind it is meant to compare.
fn covered(name: &str, rows: &[Value]) {
    assert!(!rows.is_empty(), "{name} holds no rows");
    if name == "imported analysis projections" {
        assert!(rows.iter().any(|row| !row[4].is_null()), "{name}");
    }
}

#[sqlx::test]
async fn notes_bookmarks_and_filters_match_postgres(pool: PgPool) {
    assert_eq!(SOURCES.len(), 8);
    let seeded = seed(&pool).await;
    let ids = seed_notes(&pool).await;
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    let before = rows_on_postgres(&pool, REVISIONS.0).await;

    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let mut expected = Transcript::default();
    Box::pin(notes(&postgres, &mut expected, &seeded, &ids)).await;
    for (name, sql, _) in TABLES {
        let rows = rows_on_postgres(&pool, sql).await;
        expected.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
    let rows = rows_on_postgres(&pool, REVISIONS.0).await;
    expected
        .step::<Vec<Value>>("revised", Ok(revised(&rows, &before)))
        .unwrap();

    let mut found = Transcript::default();
    Box::pin(notes(&library.facade, &mut found, &seeded, &ids)).await;
    for (name, _, sql) in TABLES {
        let rows = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sql)?) })
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        covered(name, &rows);
        found.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
    let rows = library
        .store()
        .read(|db| -> anyhow::Result<_> { Ok(rows_on_library(db, REVISIONS.1)?) })
        .await
        .unwrap();
    let revised_on_library = revised(&rows, &before);
    assert!(
        !revised_on_library.is_empty(),
        "the catalogue revises its match"
    );
    found
        .step::<Vec<Value>>("revised", Ok(revised_on_library))
        .unwrap();
    library.close().await;
    parity::require_same(&found, &expected);
}

/// The read-only cases of [`notes_timings_on_a_library_file`].
async fn measure_reads(facade: &BackendFacade, game: (Uuid, i32)) {
    let search = |q: Option<&str>, tag: Option<&str>| SearchQuery {
        q: q.map(str::to_owned),
        tag: tag.map(str::to_owned),
        ..Default::default()
    };
    for (name, query) in [
        (
            "search notes for text, first page",
            search(Some("note"), None),
        ),
        (
            "search notes for a tag, first page",
            search(None, Some("tag7")),
        ),
        (
            "search notes for text, page 3 with total",
            SearchQuery {
                page: Some(3),
                ..search(Some("note"), None)
            },
        ),
        (
            "search notes for text that is absent",
            search(Some("zzzz"), None),
        ),
    ] {
        let page = timed(name, facade.search_annotations(query)).await.unwrap();
        println!("    {} notes, total {:?}", page.items.len(), page.total);
    }
    let tags = timed("all tags", facade.list_tags(TagQuery::default()))
        .await
        .unwrap();
    println!("    {} tags", tags.len());
    timed(
        "notes of the longest game",
        facade.game_move_annotations(game.0, game.1),
    )
    .await
    .unwrap();
    timed("saved filters", facade.list_saved_searches())
        .await
        .unwrap();
}

/// Times notes, bookmarks and saved filters on a clone of a real library
/// ([`library_clone`](super::actions_tests::library_clone)), once as it is
/// and once with 5,000 more notes. With `NEONDOJO_POSTGRES`, the database the
/// file was transferred from, it also times the read-only cases there; that
/// database is only read. Opt-in:
/// `NEONDOJO_LIBRARY=<file> cargo test --release -p neondojo --lib library::notes_tests::notes_timings -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs NEONDOJO_LIBRARY, a library file to measure"]
async fn notes_timings_on_a_library_file() {
    use crate::sqlite_store::codec::Id;
    let (_folder, library, facade) = super::actions_tests::library_clone().await;
    let (game, analysed, plain) = library
        .store()
        .read(|db| -> anyhow::Result<_> {
            let game = db.query_row(
                "SELECT match_uuid, game_no FROM match_games ORDER BY position_count DESC LIMIT 1",
                [],
                |row| Ok((row.get::<_, Id>(0)?.0, row.get::<_, i32>(1)?)),
            )?;
            let analysed = db.query_row(
                "SELECT a.position_uuid FROM imported_analyses a
                 WHERE a.kind = 'checker' AND a.position_uuid IS NOT NULL
                     AND NOT EXISTS (SELECT 1 FROM saved_positions s
                         WHERE s.position_uuid = a.position_uuid)
                 ORDER BY a.id LIMIT 1",
                [],
                |row| row.get::<_, Id>(0),
            )?;
            let plain = db.query_row(
                "SELECT p.id FROM positions p WHERE NOT EXISTS (SELECT 1 FROM saved_positions s
                     WHERE s.position_uuid = p.id) ORDER BY p.id DESC LIMIT 1",
                [],
                |row| row.get::<_, Id>(0),
            )?;
            for line in db
                .prepare(&format!(
                    "EXPLAIN QUERY PLAN {}",
                    crate::imported_analysis::projections::sqlite::sources("?2")
                ))?
                .query_map(
                    rusqlite::params![crate::imported_analysis::projections::REVISION, analysed],
                    |row| row.get::<_, String>(3),
                )?
            {
                println!("  plan: {}", line?);
            }
            Ok((game, analysed.0, plain.0))
        })
        .await
        .unwrap();
    println!("SQLite library as transferred:");
    measure_reads(&facade, game).await;
    timed(
        "bookmark a position with an imported checker analysis",
        facade.bookmark_position(analysed),
    )
    .await
    .unwrap();
    timed(
        "bookmark a position without one",
        facade.bookmark_position(plain),
    )
    .await
    .unwrap();
    timed(
        "save a new position note",
        facade.save_annotations(
            AnnotationKind::Position,
            plain,
            update(&["timing"], "Timed note", 0),
        ),
    )
    .await
    .unwrap();
    timed(
        "read it",
        facade.get_annotations(AnnotationKind::Position, plain),
    )
    .await
    .unwrap();
    library
        .store()
        .write(|tx| -> anyhow::Result<()> {
            tx.execute(
                &format!(
                    "INSERT INTO annotations (id, position_uuid, tags, comment, version,
                         updated_at, search_text)
                     SELECT randomblob(16), p.id, json_array('tag' || (p.ordinal % 50)),
                         'Synthetic note ' || p.ordinal, 1, 0, {}
                     FROM positions p WHERE NOT EXISTS (SELECT 1 FROM annotations a
                         WHERE a.position_uuid = p.id)
                     ORDER BY p.id LIMIT 5000",
                    crate::library::derived::annotation_search_text(
                        "'Synthetic note ' || p.ordinal",
                        "json_array('tag' || (p.ordinal % 50))"
                    )
                ),
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    println!("SQLite library with 5,000 more notes:");
    measure_reads(&facade, game).await;
    library.close().await.unwrap();
    if let Ok(url) = std::env::var("NEONDOJO_POSTGRES") {
        let pool = PgPool::connect(&url).await.unwrap();
        let postgres = BackendFacade::new(crate::api::AppState::new(
            pool,
            crate::engine::Engine::new(MISSING_GNUBG.into()),
        ));
        println!("PostgreSQL:");
        measure_reads(&postgres, game).await;
    }
}
