//! Parity of decks and card writes: deck changes, cards added from
//! positions, matches, jobs and analysed decisions, memberships moved,
//! removed and deleted, duplicates listed and merged, card tags and saved
//! topics, on PostgreSQL and on a library transferred from it. The answers of
//! every call and the rows they leave behind are compared.
//!
//! The seed adds to the saved-positions seed, whose two decks already hold
//! the saved positions' cards, a copy of a card under a legacy signature and
//! a pair of copies of a cubeless card: the duplicates the merge resolves.
//! Cards the scenario creates get a new id on each store, so the duplicates
//! it lists are cards the transfer kept.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres},
    browse_tests::{job, seed},
    parity::{self, MISSING_GNUBG, Transcript},
    positions_tests::{Targets as Saved, by_name, seed_positions},
};
use crate::{
    domain_error::DomainError,
    facade::BackendFacade,
    learning::{
        AddCards, AddDeckCards, CardQuery, DeleteCard, DeleteCards, DuplicatePage, DuplicateQuery,
        EditCardTags, MoveCards, RemoveCards, ResolveDuplicate, SaveCardTopic, TagCard,
    },
    recurring_mistakes::MistakeReference,
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

/// A copy of a card under a legacy signature.
pub(super) const LEGACY: Uuid = Uuid::from_u128(0xc1);
/// A cubeless copy of a card under its own signature, and another copy of it
/// under a legacy signature.
pub(super) const CUBELESS: Uuid = Uuid::from_u128(0xc2);
const CUBELESS_LEGACY: Uuid = Uuid::from_u128(0xc3);
const MISSING: Uuid = Uuid::from_u128(0xdead);
/// The match whose analysis is its import.
const IMPORTED: &str = "analysis-game1.sgf";
const GNUBG: &str = "WC2014.gnubg.sgf";
/// A later copy of the GNU Backgammon match's analysis at one more ply.
const SECOND_JOB: u128 = 20;

/// Rows the scenario reads, found on PostgreSQL before the transfer, which
/// keeps their ids.
pub(super) struct Targets {
    /// A saved position of the GNU Backgammon match whose seeded card came
    /// from its whole-match analysis.
    pub(super) position: Uuid,
    imported: Uuid,
    /// Matches whose imported analysis the scenario requests by id.
    other_imports: Vec<(Uuid, String)>,
    pub(super) gnubg: Uuid,
    /// The catalog's analyses of the GNU Backgammon match.
    analyses: Vec<String>,
    /// Its latest whole-match job.
    pub(super) gnubg_job: Uuid,
    native: Vec<MistakeReference>,
    imported_decisions: Vec<MistakeReference>,
    /// An imported checker record whose position is gone.
    gone: MistakeReference,
}

/// The duplicates and analysed decisions the scenario needs beyond the
/// saved-positions seed.
pub(super) async fn seed_cards(pool: &PgPool) -> Targets {
    let id = async |sql: String| -> Uuid {
        sqlx::query_scalar(&sql)
            .fetch_one(pool)
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"))
    };
    let gnubg = id(by_name(GNUBG)).await;
    let gnubg_job = id(format!(
        "SELECT id FROM jobs WHERE match_uuid = '{gnubg}' AND kind = 'match'
             AND status = 'completed' AND game_no IS NULL
         ORDER BY created_at DESC, id DESC LIMIT 1"
    ))
    .await;
    let second = job(SECOND_JOB);
    let statements = [
        // The checker decisions of the GNU Backgammon match get their dice,
        // so its whole-match cards can be built.
        format!(
            "UPDATE move_analyses ma SET data = ma.data || jsonb_build_object('dice', to_jsonb(p.dice))
             FROM positions p WHERE p.id = ma.position_uuid AND ma.kind = 'checker'
                 AND p.match_uuid = {}",
            by_name(GNUBG)
        ),
        format!(
            "INSERT INTO jobs SELECT (jsonb_populate_record(NULL::jobs, to_jsonb(j)
                 || jsonb_build_object('id', '{second}', 'plies', j.plies + 1,
                     'created_at', j.created_at + interval '1 hour'))).*
             FROM jobs j WHERE j.id = '{gnubg_job}'"
        ),
        format!(
            "INSERT INTO match_analysis_games (job_id, game_no, summary)
             SELECT '{second}', game_no, summary FROM match_analysis_games
             WHERE job_id = '{gnubg_job}'"
        ),
        format!(
            "INSERT INTO move_analyses (job_id, position_uuid, game_no, decision_no, player, kind,
                 equity_loss, data)
             SELECT '{second}', position_uuid, game_no, decision_no, player, kind, equity_loss, data
             FROM move_analyses WHERE job_id = '{gnubg_job}'"
        ),
        format!(
            "INSERT INTO learning_cards (id, signature, payload, version, review_count,
                 anki_review_count)
             SELECT '{LEGACY}', 'legacy:' || signature, payload, 2, 1, 2 FROM learning_cards
             WHERE payload->>'kind' = 'checker' ORDER BY signature LIMIT 1"
        ),
        format!(
            "INSERT INTO learning_cards (id, signature, payload, tags)
             SELECT '{CUBELESS}', signature || ':nocube',
                 jsonb_set(payload, '{{position,cube_enabled}}', 'false'), ARRAY['cubeless']
             FROM learning_cards WHERE payload->>'kind' = 'checker'
             ORDER BY signature OFFSET 1 LIMIT 1"
        ),
        format!(
            "INSERT INTO learning_cards (id, signature, payload, version)
             SELECT '{CUBELESS_LEGACY}', 'legacy:' || signature, payload, 1
             FROM learning_cards WHERE id = '{CUBELESS}'"
        ),
        format!(
            "INSERT INTO deck_cards (deck_id, card_id)
             SELECT d.id, '{LEGACY}' FROM decks d WHERE d.name = 'Zeta'"
        ),
        format!(
            "INSERT INTO deck_cards (deck_id, card_id)
             SELECT d.id, c.id FROM decks d, learning_cards c
             WHERE d.name = 'alpha' AND c.id IN ('{CUBELESS}', '{CUBELESS_LEGACY}')"
        ),
    ];
    let statements = statements.into_iter().chain([
        // A cubeless game of the rollout match: its imported cube records
        // make no cards, its checker records do.
        "UPDATE match_games SET cube_enabled = false WHERE game_no = 2
             AND match_uuid = (SELECT id FROM matches WHERE filename = 'xg-rollout.xg')"
            .to_owned(),
    ]);
    for statement in statements {
        let changed = sqlx::query(&statement)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"))
            .rows_affected();
        assert!(changed > 0, "{statement}: no row changed");
    }
    let position = id(format!(
        "SELECT (c.payload #>> '{{source,position_id}}')::uuid FROM learning_cards c
         JOIN deck_cards dc ON dc.card_id = c.id JOIN decks d ON d.id = dc.deck_id
         WHERE d.name = 'Zeta' AND c.payload #>> '{{source,kind}}' = 'match'
             AND (c.payload #>> '{{source,match_id}}')::uuid = '{gnubg}'
         ORDER BY c.signature LIMIT 1"
    ))
    .await;
    let other_imports = sqlx::query_as(
        "SELECT match_id, analysis_id FROM analysis_catalog_sources c
         JOIN matches m ON m.id = c.match_id
         WHERE c.source = 'imported' AND m.filename IN ('hedgehog-cdf-analyzed.ogxm', 'xg-rollout.xg')
         ORDER BY m.filename",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let analyses = sqlx::query_scalar(&format!(
        "SELECT analysis_id FROM analysis_catalog_sources WHERE match_id = '{gnubg}'
         ORDER BY analysis_id"
    ))
    .fetch_all(pool)
    .await
    .unwrap();
    let native: Vec<(i32, i32)> = sqlx::query_as(&format!(
        "SELECT game_no, decision_no FROM move_analyses WHERE job_id = '{gnubg_job}'
         ORDER BY game_no, decision_no LIMIT 6"
    ))
    .fetch_all(pool)
    .await
    .unwrap();
    let imported = id(by_name(IMPORTED)).await;
    let imported_decisions: Vec<(Uuid, i32, i32)> = sqlx::query_as(&format!(
        "SELECT id, game_no, source_move_no FROM imported_analyses WHERE match_uuid = '{imported}'
         ORDER BY source_ordinal LIMIT 4"
    ))
    .fetch_all(pool)
    .await
    .unwrap();
    let gone: (Uuid, i32, i32) = sqlx::query_as(&format!(
        "SELECT id, game_no, source_move_no FROM imported_analyses
         WHERE match_uuid = '{imported}' AND kind = 'checker' AND position_uuid IS NULL
         ORDER BY source_ordinal DESC LIMIT 1"
    ))
    .fetch_one(pool)
    .await
    .unwrap();
    // The rollout match's cards in two decks: more than a page of
    // duplicates, with the ids the transfer keeps.
    let facade = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let rollout: (Uuid, String) = sqlx::query_as(
        "SELECT c.match_id, c.analysis_id FROM analysis_catalog_sources c
         JOIN matches m ON m.id = c.match_id
         WHERE c.source = 'imported' AND m.filename = 'xg-rollout.xg'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    for name in ["Rollouts", "Rollout copies"] {
        let deck = facade.create_deck(name.into()).await.unwrap();
        let added = facade
            .add_cards(
                deck.id,
                AddCards {
                    match_id: Some(rollout.0),
                    analysis_id: Some(rollout.1.clone()),
                    ..request()
                },
            )
            .await
            .unwrap();
        // More than a page of 50.
        assert!(added.total > 50, "{added:?}");
    }
    Targets {
        gone: MistakeReference {
            job_id: None,
            imported_analysis_id: Some(gone.0),
            game_no: gone.1,
            decision_no: gone.2,
        },
        position,
        imported,
        other_imports,
        gnubg,
        analyses,
        gnubg_job,
        native: native
            .into_iter()
            .map(|(game_no, decision_no)| MistakeReference {
                job_id: Some(gnubg_job),
                imported_analysis_id: None,
                game_no,
                decision_no,
            })
            .collect(),
        imported_decisions: imported_decisions
            .into_iter()
            .map(|(id, game_no, decision_no)| MistakeReference {
                job_id: None,
                imported_analysis_id: Some(id),
                game_no,
                decision_no,
            })
            .collect(),
    }
}

/// Replace due times, which each store sets when it creates a card.
fn blank_due(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(blank_due),
        Value::Object(fields) => {
            for (key, field) in fields.iter_mut() {
                if key == "due_at" {
                    *field = json!("due");
                } else {
                    blank_due(field);
                }
            }
        }
        _ => {}
    }
}

/// [`Transcript::step`] with due times blanked.
fn record<T: Serialize>(
    t: &mut Transcript,
    name: &str,
    outcome: Result<T, DomainError>,
) -> Result<T, DomainError> {
    match outcome {
        Ok(value) => {
            let mut json = serde_json::to_value(&value).unwrap();
            blank_due(&mut json);
            t.step::<Value>(name, Ok(json)).unwrap();
            Ok(value)
        }
        Err(error) => t.step::<T>(name, Err(error)),
    }
}

pub(super) fn request() -> AddCards {
    AddCards {
        analysis_id: None,
        match_id: None,
        game_no: None,
        position_id: None,
        job_id: None,
        min_loss: None,
        player: None,
        tags: vec![],
    }
}

fn tags(cards: &[(Uuid, i64)], add: &[&str], remove: &[&str]) -> EditCardTags {
    EditCardTags {
        cards: cards
            .iter()
            .map(|&(id, tags_version)| TagCard { id, tags_version })
            .collect(),
        add: add.iter().map(|tag| (*tag).to_owned()).collect(),
        remove: remove.iter().map(|tag| (*tag).to_owned()).collect(),
    }
}

/// The current version of the deck `id`.
async fn version(facade: &BackendFacade, id: Uuid) -> i64 {
    facade
        .list_decks()
        .await
        .unwrap()
        .into_iter()
        .find(|deck| deck.id == id)
        .expect("the deck exists")
        .version
}

/// Every duplicate on its pages.
async fn all_duplicates(facade: &BackendFacade, t: &mut Transcript, name: &str) -> DuplicatePage {
    let mut first = record(
        t,
        &format!("{name}: page 1"),
        facade
            .list_duplicate_cards(DuplicateQuery {
                after: None,
                page: Some(1),
            })
            .await,
    )
    .unwrap();
    let mut page = 2;
    while first.next_cursor.is_some() {
        let next = record(
            t,
            &format!("{name}: page {page}"),
            facade
                .list_duplicate_cards(DuplicateQuery {
                    after: None,
                    page: Some(page),
                })
                .await,
        )
        .unwrap();
        first.next_cursor = next.next_cursor;
        first.items.extend(next.items);
        first.peers.extend(next.peers);
        page += 1;
    }
    first
}

async fn cards(facade: &BackendFacade, t: &mut Transcript, saved: &Saved, ids: &Targets) {
    let decks = record(t, "decks", facade.list_decks().await).unwrap();
    let zeta = decks.iter().find(|deck| deck.name == "Zeta").unwrap().id;
    let alpha = decks.iter().find(|deck| deck.name == "alpha").unwrap().id;

    // Decks.
    record(t, "create: blank", facade.create_deck("  ".into()).await).ok();
    record(
        t,
        "create: too long",
        facade.create_deck("x".repeat(121)).await,
    )
    .ok();
    let gamma = record(t, "create", facade.create_deck(" Gamma ".into()).await).unwrap();
    let beta = record(t, "create beta", facade.create_deck("beta".into()).await).unwrap();
    for (name, id, expected) in [
        ("rename: negative version", gamma.id, -1),
        ("rename: stale", gamma.id, 3),
        ("rename: missing", MISSING, 0),
    ] {
        record(t, name, facade.update_deck(id, "x".into(), expected).await).ok();
    }
    record(
        t,
        "rename: blank",
        facade.update_deck(gamma.id, "".into(), gamma.version).await,
    )
    .ok();
    let gamma = record(
        t,
        "rename",
        facade
            .update_deck(gamma.id, "Gamma deck".into(), gamma.version)
            .await,
    )
    .unwrap();

    // Cards from one source.
    let position = ids.position;
    let cases = [
        (
            "add: position",
            AddCards {
                position_id: Some(position),
                tags: vec!["opening".into(), "plan::race".into()],
                ..request()
            },
        ),
        (
            "add: position again",
            AddCards {
                position_id: Some(position),
                ..request()
            },
        ),
        (
            "add: position, high minimum loss",
            AddCards {
                position_id: Some(position),
                min_loss: Some(5.0),
                ..request()
            },
        ),
        (
            "add: position, other player",
            AddCards {
                position_id: Some(position),
                player: Some(7),
                ..request()
            },
        ),
        (
            "add: position, other match",
            AddCards {
                position_id: Some(position),
                match_id: Some(ids.imported),
                ..request()
            },
        ),
        (
            "add: position, other game",
            AddCards {
                position_id: Some(position),
                game_no: Some(40),
                ..request()
            },
        ),
        (
            "add: unsaved position",
            AddCards {
                position_id: Some(saved.unsaved),
                ..request()
            },
        ),
        (
            "add: position of a running competition",
            AddCards {
                position_id: Some(saved.hidden),
                ..request()
            },
        ),
        (
            "add: missing position",
            AddCards {
                position_id: Some(MISSING),
                ..request()
            },
        ),
        (
            "add: imported match",
            AddCards {
                match_id: Some(ids.imported),
                tags: vec!["imported".into()],
                ..request()
            },
        ),
        (
            "add: imported match, one game and player",
            AddCards {
                match_id: Some(ids.imported),
                game_no: Some(1),
                player: Some(0),
                min_loss: Some(0.001),
                ..request()
            },
        ),
        (
            "add: imported match, game outside",
            AddCards {
                match_id: Some(ids.imported),
                game_no: Some(99),
                ..request()
            },
        ),
        (
            "add: native match",
            AddCards {
                match_id: Some(ids.gnubg),
                ..request()
            },
        ),
        (
            "add: native job, first game",
            AddCards {
                job_id: Some(ids.gnubg_job),
                game_no: Some(1),
                min_loss: Some(0.01),
                ..request()
            },
        ),
        (
            "add: native job, second game",
            AddCards {
                job_id: Some(ids.gnubg_job),
                game_no: Some(2),
                min_loss: Some(0.03),
                tags: vec!["native".into()],
                ..request()
            },
        ),
        (
            "add: native match, later analysis, second game",
            AddCards {
                match_id: Some(ids.gnubg),
                analysis_id: Some(format!("job:{}", job(SECOND_JOB))),
                game_no: Some(2),
                min_loss: Some(0.03),
                ..request()
            },
        ),
        (
            "add: native job, game outside",
            AddCards {
                job_id: Some(ids.gnubg_job),
                game_no: Some(99),
                ..request()
            },
        ),
        (
            "add: job and another analysis",
            AddCards {
                job_id: Some(ids.gnubg_job),
                analysis_id: Some(format!("imported:{}", ids.gnubg)),
                ..request()
            },
        ),
        (
            "add: position analysis job",
            AddCards {
                job_id: Some(job(8)),
                ..request()
            },
        ),
        (
            "add: missing job",
            AddCards {
                job_id: Some(MISSING),
                ..request()
            },
        ),
        (
            "add: missing match",
            AddCards {
                match_id: Some(MISSING),
                ..request()
            },
        ),
        (
            "add: position and job",
            AddCards {
                position_id: Some(position),
                job_id: Some(ids.gnubg_job),
                ..request()
            },
        ),
        (
            "add: no source",
            AddCards {
                game_no: Some(1),
                ..request()
            },
        ),
        (
            "add: game 0",
            AddCards {
                match_id: Some(ids.imported),
                game_no: Some(0),
                ..request()
            },
        ),
        (
            "add: bad tag",
            AddCards {
                position_id: Some(position),
                tags: vec!["a::::b".into()],
                ..request()
            },
        ),
    ];
    for (name, body) in cases {
        record(t, name, facade.add_cards(gamma.id, body).await).ok();
    }
    for (match_id, analysis_id) in &ids.other_imports {
        for (game_no, player) in [
            (None, None),
            (Some(1), None),
            (Some(2), None),
            (Some(1), Some(0)),
        ] {
            record(
                t,
                &format!("add: {analysis_id}, game {game_no:?}, player {player:?}"),
                facade
                    .add_cards(
                        gamma.id,
                        AddCards {
                            match_id: Some(*match_id),
                            analysis_id: Some(analysis_id.clone()),
                            game_no,
                            player,
                            ..request()
                        },
                    )
                    .await,
            )
            .ok();
        }
    }
    // Each analysis of a position in turn: the card's payload changes.
    for analysis in &ids.analyses {
        record(
            t,
            &format!("add: position from {analysis}"),
            facade
                .add_cards(
                    gamma.id,
                    AddCards {
                        position_id: Some(position),
                        analysis_id: Some(analysis.clone()),
                        ..request()
                    },
                )
                .await,
        )
        .ok();
    }
    record(
        t,
        "add: missing deck",
        facade
            .add_cards(
                MISSING,
                AddCards {
                    position_id: Some(position),
                    ..request()
                },
            )
            .await,
    )
    .ok();

    // Cards from saved positions and analysed decisions.
    let mut positions = saved.saved.clone();
    positions.extend([saved.unsaved, saved.hidden, MISSING, saved.saved[0]]);
    let added = record(
        t,
        "add positions",
        facade.add_positions_to_deck(beta.id, positions).await,
    )
    .unwrap();
    record(
        t,
        "add positions: none",
        facade.add_positions_to_deck(beta.id, vec![]).await,
    )
    .ok();
    record(
        t,
        "add positions: missing deck",
        facade.add_positions_to_deck(MISSING, vec![position]).await,
    )
    .ok();
    let mut decisions = ids.native.clone();
    decisions.extend(ids.imported_decisions.iter().cloned());
    decisions.push(MistakeReference {
        decision_no: 999,
        ..ids.imported_decisions[0].clone()
    });
    decisions.push(MistakeReference {
        job_id: Some(MISSING),
        ..ids.native[0].clone()
    });
    decisions.push(MistakeReference {
        job_id: None,
        imported_analysis_id: Some(MISSING),
        ..ids.native[0].clone()
    });
    decisions.push(ids.gone.clone());
    decisions.push(ids.native[0].clone());
    record(
        t,
        "add decisions",
        facade.add_decisions_to_deck(gamma.id, decisions).await,
    )
    .ok();
    record(
        t,
        "add decisions: both sources",
        facade
            .add_decisions_to_deck(
                gamma.id,
                vec![MistakeReference {
                    imported_analysis_id: Some(MISSING),
                    ..ids.native[0].clone()
                }],
            )
            .await,
    )
    .ok();
    record(t, "decks after adding", facade.list_decks().await).unwrap();

    // Duplicates.
    let listed = record(
        t,
        "duplicates",
        facade.list_duplicate_cards(DuplicateQuery::default()).await,
    )
    .unwrap();
    if let Some(after) = listed.next_cursor {
        record(
            t,
            "duplicates: after",
            facade
                .list_duplicate_cards(DuplicateQuery {
                    after: Some(after),
                    page: None,
                })
                .await,
        )
        .unwrap();
    }
    for (name, query) in [
        (
            "duplicates: page and cursor",
            DuplicateQuery {
                after: Some(MISSING),
                page: Some(1),
            },
        ),
        (
            "duplicates: page 0",
            DuplicateQuery {
                after: None,
                page: Some(0),
            },
        ),
        (
            "duplicates: page past the end",
            DuplicateQuery {
                after: None,
                page: Some(40),
            },
        ),
    ] {
        record(t, name, facade.list_duplicate_cards(query).await).ok();
    }
    let duplicates = all_duplicates(facade, t, "duplicates").await;

    // Tags.
    record(t, "tags", facade.suggest_card_tags().await).unwrap();
    let tagged: Vec<(Uuid, i64)> = duplicates
        .items
        .iter()
        .take(3)
        .map(|item| (item.card.id, item.card.tags_version))
        .collect();
    let changed = record(
        t,
        "tag",
        facade
            .update_card_tags(tags(&tagged, &["review", "Opening::Line"], &["opening"]))
            .await,
    )
    .unwrap();
    record(
        t,
        "tag: unchanged",
        facade
            .update_card_tags(tags(
                &changed
                    .iter()
                    .map(|card| (card.id, card.tags_version))
                    .collect::<Vec<_>>(),
                &["review"],
                &[],
            ))
            .await,
    )
    .unwrap();
    let too_many: Vec<String> = (0..31).map(|n| format!("t{n:02}")).collect();
    let too_many: Vec<&str> = too_many.iter().map(String::as_str).collect();
    for (name, body) in [
        ("tag: stale", tags(&tagged, &["x"], &[])),
        ("tag: missing card", tags(&[(MISSING, 0)], &["x"], &[])),
        (
            "tag: a card twice",
            tags(&[tagged[0], tagged[0]], &["x"], &[]),
        ),
        ("tag: no cards", tags(&[], &["x"], &[])),
        (
            "tag: too many",
            tags(&changed_versions(&changed), &too_many, &[]),
        ),
        (
            "tag: too many on a card",
            tags(&changed_versions(&changed), &too_many[..29], &[]),
        ),
        (
            "tag: negative version",
            tags(&[(tagged[0].0, -1)], &["x"], &[]),
        ),
    ] {
        record(t, name, facade.update_card_tags(body).await).ok();
    }
    record(t, "tags after tagging", facade.suggest_card_tags().await).unwrap();

    // Topics.
    record(t, "topics", facade.list_card_topics().await).unwrap();
    let opening = record(
        t,
        "save topic",
        facade
            .save_card_topic(SaveCardTopic {
                name: " Openings ".into(),
                filter: CardQuery {
                    tag: Some("opening".into()),
                    deck_id: Some(gamma.id),
                    ..CardQuery::default()
                },
            })
            .await,
    )
    .unwrap();
    for (name, topic, filter) in [
        ("save topic: same name", "openings", CardQuery::default()),
        ("save topic: blank", " ", CardQuery::default()),
        (
            "save topic: page",
            "Paged",
            CardQuery {
                page: Some(2),
                ..CardQuery::default()
            },
        ),
        ("save topic: second", "race", CardQuery::default()),
        ("save topic: third", "Zug", CardQuery::default()),
    ] {
        record(
            t,
            name,
            facade
                .save_card_topic(SaveCardTopic {
                    name: topic.into(),
                    filter,
                })
                .await,
        )
        .ok();
    }
    record(t, "topics after saving", facade.list_card_topics().await).unwrap();
    record(
        t,
        "delete topic",
        facade.delete_card_topic(opening.id).await,
    )
    .unwrap();
    record(
        t,
        "delete topic: again",
        facade.delete_card_topic(opening.id).await,
    )
    .ok();
    record(t, "topics after deleting", facade.list_card_topics().await).unwrap();
    let saved_topics = facade.list_card_topics().await.unwrap().len();
    for n in saved_topics..200 {
        facade
            .save_card_topic(SaveCardTopic {
                name: format!("Topic {n:03}"),
                filter: CardQuery::default(),
            })
            .await
            .unwrap();
    }
    record(
        t,
        "save topic: over the limit",
        facade
            .save_card_topic(SaveCardTopic {
                name: "One too many".into(),
                filter: CardQuery::default(),
            })
            .await,
    )
    .ok();
    record(t, "topics at the limit", facade.list_card_topics().await).unwrap();

    // Memberships.
    let mut new_cards: Vec<Uuid> = Vec::new();
    for id in added.items.iter().filter_map(|item| item.card_id) {
        if !new_cards.contains(&id) {
            new_cards.push(id);
        }
    }
    let moving: Vec<Uuid> = new_cards.iter().copied().take(4).collect();
    let beta_version = version(facade, beta.id).await;
    let gamma_version = version(facade, gamma.id).await;
    for (name, deck, body) in [
        (
            "add to deck: stale",
            gamma.id,
            AddDeckCards {
                expected_version: gamma_version + 1,
                card_ids: moving.clone(),
            },
        ),
        (
            "add to deck: missing card",
            gamma.id,
            AddDeckCards {
                expected_version: gamma_version,
                card_ids: vec![moving[0], MISSING],
            },
        ),
        (
            "add to deck: a card twice",
            gamma.id,
            AddDeckCards {
                expected_version: gamma_version,
                card_ids: vec![moving[0], moving[0]],
            },
        ),
        (
            "add to deck: missing deck",
            MISSING,
            AddDeckCards {
                expected_version: 0,
                card_ids: moving.clone(),
            },
        ),
        (
            "add to deck",
            gamma.id,
            AddDeckCards {
                expected_version: gamma_version,
                card_ids: moving.clone(),
            },
        ),
    ] {
        record(t, name, facade.add_deck_cards(deck, body).await).ok();
    }
    let gamma_version = version(facade, gamma.id).await;
    record(
        t,
        "add to deck: already there",
        facade
            .add_deck_cards(
                gamma.id,
                AddDeckCards {
                    expected_version: gamma_version,
                    card_ids: moving.clone(),
                },
            )
            .await,
    )
    .unwrap();
    record(t, "decks after adding to a deck", facade.list_decks().await).unwrap();
    let gamma_version = version(facade, gamma.id).await;
    let unmoved = new_cards[new_cards.len() - 1];
    for (name, source, body) in [
        (
            "move: same deck",
            beta.id,
            MoveCards {
                source_version: beta_version,
                target_id: beta.id,
                target_version: beta_version,
                card_ids: moving.clone(),
            },
        ),
        (
            "move: missing source, stale target",
            MISSING,
            MoveCards {
                source_version: 0,
                target_id: gamma.id,
                target_version: gamma_version + 1,
                card_ids: moving.clone(),
            },
        ),
        (
            "move: stale source",
            beta.id,
            MoveCards {
                source_version: beta_version + 1,
                target_id: zeta,
                target_version: version(facade, zeta).await,
                card_ids: moving.clone(),
            },
        ),
        (
            "move: stale target",
            beta.id,
            MoveCards {
                source_version: beta_version,
                target_id: zeta,
                target_version: 99,
                card_ids: moving.clone(),
            },
        ),
        (
            "move: card not in the source",
            alpha,
            MoveCards {
                source_version: version(facade, alpha).await,
                target_id: gamma.id,
                target_version: gamma_version,
                card_ids: vec![MISSING],
            },
        ),
        (
            "move",
            beta.id,
            MoveCards {
                source_version: beta_version,
                target_id: gamma.id,
                target_version: gamma_version,
                card_ids: vec![moving[0], moving[1], unmoved],
            },
        ),
    ] {
        record(t, name, facade.move_cards(source, body).await).ok();
    }
    let beta_version = version(facade, beta.id).await;
    for (name, deck, body) in [
        (
            "remove: not a member",
            beta.id,
            RemoveCards {
                expected_version: beta_version,
                card_ids: vec![moving[0]],
            },
        ),
        (
            "remove: stale",
            beta.id,
            RemoveCards {
                expected_version: beta_version + 1,
                card_ids: vec![moving[2]],
            },
        ),
        (
            "remove: none",
            beta.id,
            RemoveCards {
                expected_version: beta_version,
                card_ids: vec![],
            },
        ),
        (
            "remove",
            beta.id,
            RemoveCards {
                expected_version: beta_version,
                card_ids: vec![moving[2]],
            },
        ),
    ] {
        record(t, name, facade.remove_deck_cards(deck, body).await).ok();
    }
    record(t, "decks after moving", facade.list_decks().await).unwrap();

    // Deleting cards, with the memberships the duplicates list shows.
    let duplicates = all_duplicates(facade, t, "duplicates before deleting").await;
    let doomed: Vec<DeleteCard> = duplicates
        .items
        .iter()
        // Cards in several decks, none of the copies the merge resolves.
        .filter(|item| item.copies == 1)
        .rev()
        .take(2)
        .map(|item| DeleteCard {
            id: item.card.id,
            version: item.card.version,
            deck_ids: item.decks.iter().map(|deck| deck.id).collect(),
        })
        .collect();
    let changed_decks = |cards: &[DeleteCard]| {
        cards
            .iter()
            .map(|card| DeleteCard {
                id: card.id,
                version: card.version,
                deck_ids: card.deck_ids[1..].to_vec(),
            })
            .collect::<Vec<_>>()
    };
    let stale = |cards: &[DeleteCard]| {
        cards
            .iter()
            .map(|card| DeleteCard {
                id: card.id,
                version: card.version + 1,
                deck_ids: card.deck_ids.clone(),
            })
            .collect::<Vec<_>>()
    };
    for (name, cards) in [
        ("delete: other memberships", changed_decks(&doomed)),
        ("delete: stale", stale(&doomed)),
        (
            "delete: missing",
            vec![DeleteCard {
                id: MISSING,
                version: 0,
                deck_ids: vec![],
            }],
        ),
        (
            "delete: negative version",
            vec![DeleteCard {
                id: doomed[0].id,
                version: -1,
                deck_ids: vec![],
            }],
        ),
        ("delete", doomed),
    ] {
        record(t, name, facade.delete_cards(DeleteCards { cards }).await).ok();
    }

    // Merging duplicates.
    let duplicates = all_duplicates(facade, t, "duplicates before merging").await;
    let card = |id: Uuid| {
        duplicates
            .peers
            .values()
            .flatten()
            .find(|peer| peer.id == id)
            .unwrap_or_else(|| panic!("{id} is listed among the peers"))
    };
    let peers_of = |id: Uuid| {
        duplicates
            .peers
            .values()
            .find(|peers| peers.iter().any(|peer| peer.id == id))
            .unwrap()
    };
    let canonical = peers_of(LEGACY)
        .iter()
        .find(|peer| peer.id != LEGACY)
        .unwrap();
    let (legacy, cubeless, cubeless_legacy) = (card(LEGACY), card(CUBELESS), card(CUBELESS_LEGACY));
    for (name, body) in [
        (
            "merge: one card",
            ResolveDuplicate {
                keep_id: LEGACY,
                keep_version: legacy.version,
                delete_id: LEGACY,
                delete_version: legacy.version,
            },
        ),
        (
            "merge: negative version",
            ResolveDuplicate {
                keep_id: LEGACY,
                keep_version: -1,
                delete_id: canonical.id,
                delete_version: canonical.version,
            },
        ),
        (
            "merge: stale",
            ResolveDuplicate {
                keep_id: LEGACY,
                keep_version: legacy.version + 1,
                delete_id: canonical.id,
                delete_version: canonical.version,
            },
        ),
        (
            "merge: missing",
            ResolveDuplicate {
                keep_id: MISSING,
                keep_version: 0,
                delete_id: canonical.id,
                delete_version: canonical.version,
            },
        ),
        (
            "merge: different questions",
            ResolveDuplicate {
                keep_id: LEGACY,
                keep_version: legacy.version,
                delete_id: CUBELESS,
                delete_version: cubeless.version,
            },
        ),
        (
            "merge: keep the legacy copy",
            ResolveDuplicate {
                keep_id: LEGACY,
                keep_version: legacy.version,
                delete_id: canonical.id,
                delete_version: canonical.version,
            },
        ),
        (
            "merge: keep the cubeless card",
            ResolveDuplicate {
                keep_id: CUBELESS,
                keep_version: cubeless.version,
                delete_id: CUBELESS_LEGACY,
                delete_version: cubeless_legacy.version,
            },
        ),
    ] {
        record(t, name, facade.merge_duplicate_cards(body).await).ok();
    }
    all_duplicates(facade, t, "duplicates after merging").await;

    // Deleting decks.
    record(
        t,
        "delete deck: stale",
        facade.delete_deck(beta.id, 99).await,
    )
    .ok();
    record(
        t,
        "delete deck: missing",
        facade.delete_deck(MISSING, 0).await,
    )
    .ok();
    let beta_version = version(facade, beta.id).await;
    record(
        t,
        "delete deck",
        facade.delete_deck(beta.id, beta_version).await,
    )
    .unwrap();
    record(t, "decks at the end", facade.list_decks().await).unwrap();
}

fn changed_versions(cards: &[crate::learning::CardTags]) -> Vec<(Uuid, i64)> {
    cards
        .iter()
        .map(|card| (card.id, card.tags_version))
        .collect()
}

/// Rows the scenario writes: PostgreSQL and SQLite forms. Cards are named by
/// signature; a card's due time is the time it was created at, or not.
const TABLES: [(&str, &str, &str); 4] = [
    (
        "decks",
        "SELECT json_build_array(d.name, d.version,
             (SELECT count(*) FROM deck_cards dc WHERE dc.deck_id = d.id))::text
         FROM decks d ORDER BY d.name COLLATE \"C\"",
        "SELECT json_array(d.name, d.version,
             (SELECT count(*) FROM deck_cards dc WHERE dc.deck_id = d.id))
         FROM decks d ORDER BY d.name",
    ),
    (
        "deck cards",
        "SELECT json_build_array(d.name, c.signature)::text
         FROM deck_cards dc JOIN decks d ON d.id = dc.deck_id
         JOIN learning_cards c ON c.id = dc.card_id
         ORDER BY d.name COLLATE \"C\", c.signature COLLATE \"C\"",
        "SELECT json_array(d.name, c.signature)
         FROM deck_cards dc JOIN decks d ON d.id = dc.deck_id
         JOIN learning_cards c ON c.id = dc.card_id
         ORDER BY d.name, c.signature",
    ),
    (
        "cards",
        "SELECT json_build_array(c.signature, c.payload, c.version, c.review_count,
             c.anki_review_count, to_json(c.tags), c.tags_version, c.due_at = c.created_at,
             c.updated_at = c.created_at, c.id::text)::text
         FROM learning_cards c ORDER BY c.signature COLLATE \"C\"",
        "SELECT json_array(c.signature, json(c.payload), c.version, c.review_count,
             c.anki_review_count, json(c.tags), c.tags_version,
             json(iif(c.due_at = c.created_at, 'true', 'false')),
             json(iif(c.updated_at = c.created_at, 'true', 'false')), nd_uuid(c.id))
         FROM learning_cards c ORDER BY c.signature",
    ),
    (
        "topics",
        "SELECT json_build_array(t.name, t.filter)::text FROM card_topics t
         ORDER BY t.name COLLATE \"C\"",
        "SELECT json_array(t.name, json(t.filter)) FROM card_topics t ORDER BY t.name",
    ),
];

/// The scenario left rows of each kind it is meant to compare.
fn covered(name: &str, rows: &[Value]) {
    assert!(!rows.is_empty(), "{name} holds no rows");
    if name == "cards" {
        let signature = |row: &Value| row[0].as_str().unwrap().to_owned();
        assert!(
            rows.iter()
                .any(|row| signature(row).ends_with(":nocube")
                    && !signature(row).starts_with("legacy:")),
            "the cubeless card keeps its signature"
        );
        assert!(
            !rows
                .iter()
                .any(|row| row[9] == json!(LEGACY.to_string())
                    && signature(row).starts_with("legacy:")),
            "the legacy copy takes the signature of the card it replaced"
        );
        assert!(
            rows.iter()
                .any(|row| row[2].as_i64() > Some(0) && row[8] == json!(false)),
            "a card's payload changed"
        );
        assert!(
            rows.iter().any(|row| row[6].as_i64() > Some(0)),
            "a card's tags changed"
        );
    }
}

/// Number the card ids the stores generate in the order of their rows.
fn number_ids(rows: &mut [Value], kept: &std::collections::HashSet<String>) {
    for row in rows {
        let id = row.as_array_mut().unwrap().last_mut().unwrap();
        if !kept.contains(id.as_str().unwrap()) {
            *id = json!("new");
        }
    }
}

#[sqlx::test]
async fn decks_and_card_writes_match_postgres(pool: PgPool) {
    seed(&pool).await;
    let saved = seed_positions(&pool).await;
    let ids = seed_cards(&pool).await;
    let kept: std::collections::HashSet<String> =
        sqlx::query_scalar("SELECT id::text FROM learning_cards")
            .fetch_all(&pool)
            .await
            .unwrap()
            .into_iter()
            .collect();
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;

    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let mut expected = Transcript::default();
    Box::pin(cards(&postgres, &mut expected, &saved, &ids)).await;
    for (name, sql, _) in TABLES {
        let mut rows = rows_on_postgres(&pool, sql).await;
        if name == "cards" {
            number_ids(&mut rows, &kept);
        }
        expected.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }

    let mut found = Transcript::default();
    Box::pin(cards(&library.facade, &mut found, &saved, &ids)).await;
    for (name, _, sql) in TABLES {
        let mut rows = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sql)?) })
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        if name == "cards" {
            number_ids(&mut rows, &kept);
        }
        covered(name, &rows);
        found.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
    library.close().await;
    parity::require_same(&found, &expected);
}
