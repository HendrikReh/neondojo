//! Exercise the facade, JSON-RPC client and SQLite migration in one process.
use super::TEST_ADDRESS;
use crate::{
    api::AppState,
    engine::Engine,
    facade::BackendFacade,
    learning::{Rating, scheduler},
    library::{Library, SCHEMA},
    match_assessment::AssessmentProvider,
    sqlite_store::{Schema, Store, codec::Id},
};
use anyhow::Result;
use axum::{Router, http::HeaderMap, routing::post};
use rusqlite::params;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use uuid::Uuid;

const CARD: Uuid = Uuid::from_u128(1);
const DECK: Uuid = Uuid::from_u128(2);
const BACKFILL: Uuid = Uuid::from_u128(3);
const UNRATED: Uuid = Uuid::from_u128(4);
const IDENTITY: &str = "4HPwATDgc/ABMA:cInlAAAAAAAE:checker";
const BACKFILL_IDENTITY: &str = "4HPwATDgc/ABMA:cInlAAAAAAAB:checker";
const UNRATED_IDENTITY: &str = "4HPwATDgc/ABMA:cInlAAAAAAAC:checker";
const LOCAL_MS: i64 = 1_700_000_000_000;
// Anki's global review IDs interleave two different cards in chronological order.
const UNRATED_FIRST: i64 = LOCAL_MS - 110;
const BACKFILL_REVIEW: i64 = LOCAL_MS - 109;
const UNRATED_LAST: i64 = LOCAL_MS - 108;
const DUE_US: i64 = (LOCAL_MS + 2 * 86_400_000) * 1_000;
const GRADES: [&str; 4] = ["again", "good", "hard", "easy"];
const INTERVALS: [i64; 4] = [60, 86_400, 300, 172_800];
static V1: Schema = Schema {
    steps: &[SCHEMA.steps[0]],
    latest_unreleased: false,
    ..SCHEMA
};

async fn old_library(path: &std::path::Path) -> Result<()> {
    let store = Store::open(path.to_owned(), &V1).await?;
    store.write(|db| -> Result<()> {
        let version: usize = db.pragma_query_value(None,"user_version",|r|r.get(0))?;
        assert_eq!(version, 1);
        let payload = json!({"kind":"checker","players":["White","Black"],"prompt":"Which play?","played":"8/5 6/5",
            "source":{"kind":"analysis","match_id":CARD,"game_no":1},
            "position":{"id":CARD,"match_uuid":CARD,"ordinal":0,"game_no":1,"ply":1,"player":0,"dice":[3,1],
                "board":[0,-2,0,0,0,0,5,0,3,0,0,0,-5,5,0,0,0,-3,0,-5,0,0,0,0,2,0],
                "position_id":"4HPwATDgc/ABMA","gnubg_match_id":"cInlAAAAAAAE","notation":"8/5 6/5"},
            "solution":{"engine":"GNUbg","plies":1,"candidates":[]}
        });
        db.execute("INSERT INTO decks(id,name,created_at) VALUES(?,'Old native deck',0)",[Id(DECK)])?;
        db.execute("INSERT INTO learning_cards(id,signature,payload,due_at,created_at,updated_at,review_count,version,stability,difficulty,last_review)
                    VALUES(?,?,?, ?,0,0,4,5,6.25,5.5,?)",params![Id(CARD),IDENTITY,payload.to_string(),DUE_US,(LOCAL_MS+3)*1_000])?;
        db.execute("INSERT INTO deck_cards VALUES(?,?)",params![Id(DECK),Id(CARD)])?;
        for (id, identity, match_id, received) in [
            (BACKFILL, BACKFILL_IDENTITY, "cInlAAAAAAAB", 1),
            (UNRATED, UNRATED_IDENTITY, "cInlAAAAAAAC", 0),
        ] {
            let mut payload = payload.clone();
            payload["position"]["id"] = json!(id);
            payload["position"]["gnubg_match_id"] = json!(match_id);
            db.execute(
                "INSERT INTO learning_cards
                 (id,signature,payload,due_at,created_at,updated_at,anki_review_count)
                 VALUES (?1,?2,?3,?4,0,0,?5)",
                params![Id(id), identity, payload.to_string(), DUE_US, received],
            )?;
            db.execute("INSERT INTO deck_cards VALUES(?1,?2)", params![Id(DECK), Id(id)])?;
        }
        // A pre-seeding sync received this review while leaving FSRS memory empty.
        db.execute(
            "INSERT INTO anki_received_reviews (card_id, review_id, rating) VALUES (?1, ?2, 'good')",
            params![Id(BACKFILL), BACKFILL_REVIEW],
        )?;
        for (i,grade) in GRADES.iter().enumerate() {
            let request = Id(Uuid::from_u128(i as u128 + 10));
            db.execute("INSERT INTO review_sessions(id,card_id,card_version,expires_at) VALUES(?,?,?,0)",
                params![request, Id(CARD), i+1])?;
            let result = json!({"interval_seconds":INTERVALS[i],"difficulty":5.5,"review_count":i+1});
            db.execute("INSERT INTO card_reviews VALUES(?1,?2,?2,?3,?4,?5)",
                params![Id(CARD),request,grade,result.to_string(),(LOCAL_MS+i as i64)*1_000])?;
        }
        Ok(())
    }).await?;
    store.close().await
}

#[derive(Default)]
struct Remote {
    attempts: Vec<Value>,
    exported: Vec<Value>,
    confirmations: usize,
}

impl Remote {
    fn rpc(&mut self, frame: Value) -> Value {
        assert_eq!(frame["jsonrpc"], "2.0");
        assert_eq!(frame["id"], 1);
        let p = &frame["params"];
        let result = match frame["method"].as_str().unwrap() {
            "collection.get" => json!({"profile":"Test profile","session":"ticket"}),
            "notes.search" => {
                let query = p["query"].as_str().unwrap();
                let identities = query
                    .strip_prefix(r#""note:NeonDojo Decision v1" ("#)
                    .and_then(|terms| terms.strip_suffix(')'))
                    .unwrap();
                let mut terms: Vec<_> = identities.split(" OR ").collect();
                terms.sort_unstable();
                let mut expected = [IDENTITY, BACKFILL_IDENTITY, UNRATED_IDENTITY]
                    .map(|identity| format!(r#""Identity:{identity}""#));
                expected.sort_unstable();
                assert_eq!(terms, expected);
                assert_eq!(p["session"], "ticket");
                json!({"ids":["20","21","22"],"nextCursor":null})
            }
            "notes.getMany" => {
                assert_eq!(p, &json!({"ids":["20","21","22"],"session":"ticket"}));
                json!({"items":[
                    {"result":{"fields":{"Identity":IDENTITY},"cardIds":["30"]}},
                    {"result":{"fields":{"Identity":BACKFILL_IDENTITY},"cardIds":["31"]}},
                    {"result":{"fields":{"Identity":UNRATED_IDENTITY},"cardIds":["32"]}}
                ]})
            }
            "reviews.list" => {
                let mut ids: Vec<_> = p["cardIds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|id| id.as_str().unwrap())
                    .collect();
                ids.sort_unstable();
                assert_eq!(ids, ["30", "31", "32"]);
                assert_eq!(p["limit"], 1000);
                assert_eq!(p["session"], "ticket");

                let review = |id: i64, card: &str, rating: &str| {
                    json!({
                        "id":id.to_string(),"cardId":card,"rating":rating,
                        "kind":"review","interval":{"unit":"days","value":4},
                        "previousInterval":{"unit":"days","value":2},
                        "factor":{"value":2500},"elapsedMs":500
                    })
                };
                let mut reviews: Vec<_> = GRADES
                    .iter()
                    .enumerate()
                    .map(|(i, grade)| review(LOCAL_MS - 100 + i as i64, "30", grade))
                    .collect();
                reviews.extend([
                    review(UNRATED_LAST, "32", "easy"),
                    review(BACKFILL_REVIEW, "31", "good"),
                    review(UNRATED_FIRST, "32", "again"),
                ]);
                reviews.extend_from_slice(&self.exported);
                json!({"items":reviews})
            }
            "advanced.reviews.import" => {
                assert_eq!(p["session"], "ticket");
                let batch = p["reviews"].clone();
                self.attempts.push(batch.clone());
                if self.attempts.len() == 1 {
                    return json!({"jsonrpc":"2.0","id":1,"error":{"message":"Injected transfer interruption"}});
                }
                assert_eq!(
                    self.attempts.len(),
                    2,
                    "previously exported grades sent again"
                );
                self.exported = batch.as_array().unwrap().clone();
                json!({"operationId":"import-1"})
            }
            "operations.get" => {
                assert_eq!(p, &json!({"operationId":"import-1"}));
                self.confirmations += 1;
                json!({"state":"succeeded","result":{"changedCount":self.exported.len()}})
            }
            other => panic!("Unexpected AnkiConnect method {other}"),
        };
        json!({"jsonrpc":"2.0","id":1,"result":result})
    }
}

async fn assert_storage(store: &Store) -> Result<()> {
    store.read(|db| -> Result<()> {
        let version: usize = db.pragma_query_value(None,"user_version",|r|r.get(0))?;
        assert_eq!(version,SCHEMA.steps.len());
        let state=db.query_row("SELECT version,due_at,review_count,anki_review_count,stability,difficulty,last_review FROM learning_cards WHERE id=?",
            [Id(CARD)], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?,r.get::<_,f64>(4)?,r.get::<_,f64>(5)?,r.get::<_,i64>(6)?)))?;
        assert_eq!(state,(5,DUE_US,4,4,6.25,5.5,(LOCAL_MS+3)*1_000));
        let local=db.prepare("SELECT r.rating,r.reviewed_at,e.review_id,r.result->>'interval_seconds'
            FROM card_reviews r JOIN anki_review_exports e USING (card_id,request_id)
            WHERE r.card_id=? ORDER BY r.reviewed_at")?
            .query_map([Id(CARD)],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let remote=db.prepare("SELECT rating,review_id FROM anki_received_reviews WHERE card_id=? ORDER BY review_id")?
            .query_map([Id(CARD)],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        assert_eq!((local.len(),remote.len()),(4,4));
        for (i,grade) in GRADES.iter().enumerate() {
            let id=LOCAL_MS+i as i64;
            assert_eq!(local[i],(grade.to_string(),id*1_000,id,INTERVALS[i]));
            assert_eq!(remote[i],(grade.to_string(),id-100));
        }
        assert_seeded_card(db, BACKFILL, &[(BACKFILL_REVIEW, Rating::Good)])?;
        assert_seeded_card(
            db, UNRATED, &[(UNRATED_FIRST, Rating::Again), (UNRATED_LAST, Rating::Easy)],
        )?;
        Ok(())
    }).await
}

fn assert_seeded_card(
    db: &rusqlite::Connection,
    id: Uuid,
    reviews: &[(i64, Rating)],
) -> Result<()> {
    let (review_count, anki_count, due_at, version, stability, difficulty, last_review) = db
        .query_row(
            "SELECT review_count, anki_review_count, due_at, version, stability, difficulty,
                    last_review FROM learning_cards WHERE id = ?1",
            [Id(id)],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<f64>>(4)?,
                    row.get::<_, Option<f64>>(5)?,
                    row.get::<_, Option<i64>>(6)?,
                ))
            },
        )?;
    assert_eq!(
        (review_count, anki_count, due_at, version),
        (0, reviews.len() as i64, DUE_US, 0)
    );

    let stored = db.prepare(
        "SELECT review_id, rating FROM anki_received_reviews WHERE card_id = ?1 ORDER BY review_id",
    )?.query_map([Id(id)], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let expected: Vec<_> = reviews
        .iter()
        .map(|(id, rating)| (*id, rating.as_str().to_string()))
        .collect();
    assert_eq!(stored, expected);

    let (memory, last) = scheduler::replay_anki(reviews)?.expect("seeded Anki history");
    assert_eq!(
        (stability, difficulty, last_review),
        (
            Some(f64::from(memory.stability)),
            Some(f64::from(memory.difficulty)),
            Some(last.timestamp_micros())
        ),
        "wrong FSRS memory for {id}",
    );
    Ok(())
}

#[tokio::test]
async fn upgraded_library_syncs_reviews_with_ankiconnect_and_retries_idempotently() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("old.sqlite");
    old_library(&path).await?;
    let library = Library::open(path).await?;
    let state = AppState::on_library(
        library.clone(),
        Engine::new("/missing/gnubg".into()),
        AssessmentProvider::unavailable(),
        Some("mock-token".into()),
    )
    .await?;
    let facade = BackendFacade::new(state);
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let address = listener.local_addr()?;
    let remote = Arc::new(Mutex::new(Remote::default()));
    let handler = Arc::clone(&remote);
    let app = Router::new().route(
        "/api/v1",
        post(move |headers: HeaderMap, body: String| async move {
            assert_eq!(headers["authorization"], "Bearer mock-token");
            handler
                .lock()
                .unwrap()
                .rpc(serde_json::from_str(&body).unwrap())
                .to_string()
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    TEST_ADDRESS
        .scope(address, async {
            let failed = facade.sync_deck_with_anki(DECK).await.unwrap_err();
            assert!(
                failed
                    .to_string()
                    .contains("Injected transfer interruption"),
                "{failed}"
            );
            assert_storage(library.store()).await?;
            let retried = facade.sync_deck_with_anki(DECK).await?;
            assert_eq!(retried.profile, "Test profile");
            assert_eq!(
                (
                    retried.matched_cards,
                    retried.unmatched_cards,
                    retried.received_reviews,
                    retried.sent_reviews
                ),
                (3, 0, 0, 4)
            );
            let repeated = facade.sync_deck_with_anki(DECK).await?;
            assert_eq!((repeated.received_reviews, repeated.sent_reviews), (0, 0));
            assert_storage(library.store()).await
        })
        .await?;
    server.abort();
    let _ = server.await;
    {
        let remote = remote.lock().unwrap();
        assert_eq!(remote.confirmations, 1);
        assert_eq!(remote.attempts.len(), 2);
        assert_eq!(remote.attempts[0], remote.attempts[1]);
        let intervals = [
            json!({"unit":"seconds","value":60}),
            json!({"unit":"days","value":1}),
            json!({"unit":"seconds","value":300}),
            json!({"unit":"days","value":2}),
        ];
        assert_eq!(remote.exported.len(), 4);
        for (i, r) in remote.exported.iter().enumerate() {
            assert_eq!(
                r,
                &json!({"id":(LOCAL_MS+i as i64).to_string(),"cardId":"30","rating":GRADES[i],
                "interval":intervals[i],"previousInterval":if i==0 {json!({"unit":"days","value":0})} else {intervals[i-1].clone()},
                "factor":{"encoding":"fsrsNormalizedDifficulty","value":600},"elapsedMs":0,
                "kind":(["learning","review","relearning","review"][i])})
            );
        }
    }
    library.close().await
}
