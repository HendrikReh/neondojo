//! Library-wide lookup of graded errors in imported XG decisions.
use super::{DecisionLibrary, ReviewKind, ReviewRow, ReviewTarget};
use crate::{
    configuration::ErrorThresholds,
    import::MatchFormat,
    imported_analysis::ImportedAnalysisData,
    model::{MatchGame, MoveSeverity},
    move_catalog::StoredMove,
    recurring_mistakes::imported_projection,
};
use anyhow::{Result, ensure};
use rusqlite::{Connection, Transaction, params};
use uuid::Uuid;

const PAGE_SIZE: usize = 15;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ErrorSearchCursor {
    loss_key: f64,
    source_hash: [u8; 32],
    game_no: i32,
    move_no: i32,
    kind: i32,
}

impl Default for ErrorSearchCursor {
    fn default() -> Self {
        Self {
            loss_key: f64::NEG_INFINITY,
            source_hash: [0; 32],
            game_no: 0,
            move_no: 0,
            kind: 0,
        }
    }
}

#[derive(Debug)]
pub struct ErrorSearchHit {
    pub source_hash: [u8; 32],
    pub match_name: String,
    pub player: String,
    pub row: ReviewRow,
}

#[derive(Debug)]
pub struct ErrorSearchPage {
    pub items: Vec<ErrorSearchHit>,
    /// Reuse with the same player and decision-type filters.
    pub next: Option<ErrorSearchCursor>,
}

impl DecisionLibrary {
    pub async fn search_errors(
        &self,
        player: String,
        kind: Option<ReviewKind>,
        after: Option<ErrorSearchCursor>,
    ) -> Result<ErrorSearchPage> {
        let player = player.trim().to_lowercase();
        ensure!(
            player.chars().count() <= 200,
            "Player name must be at most 200 characters"
        );
        if player.is_empty() {
            return Ok(ErrorSearchPage {
                items: Vec::new(),
                next: None,
            });
        }
        let after = after.unwrap_or_default();
        let kind = kind.map(kind_key);
        let rows = match self {
            Self::Sqlite(db) => {
                db.read(move |db| sqlite_page(&db, &player, kind, after))
                    .await?
            }
            Self::Postgres(core) => postgres_page(&core.state().pool, &player, kind, after).await?,
        };
        let mut items = rows
            .into_iter()
            .map(ErrorSearchRecord::into_hit)
            .collect::<Result<Vec<_>>>()?;
        let next = if items.len() > PAGE_SIZE {
            items.pop();
            items.last().map(|hit| ErrorSearchCursor {
                loss_key: -hit.row.equity_loss.unwrap_or_default(),
                source_hash: hit.source_hash,
                game_no: hit.row.game_no,
                move_no: hit.row.move_no,
                kind: kind_key(hit.row.kind),
            })
        } else {
            None
        };
        Ok(ErrorSearchPage { items, next })
    }
}

fn kind_key(kind: ReviewKind) -> i32 {
    i32::from(kind == ReviewKind::Checker)
}

#[derive(sqlx::FromRow)]
struct ErrorSearchRecord {
    event_id: Uuid,
    source_hash: Vec<u8>,
    match_name: String,
    player: String,
    player_color: i32,
    game_no: i32,
    move_no: i32,
    checker_ply: Option<i32>,
    notation: String,
    kind: i32,
    before_roll: bool,
    loss_key: f64,
}

impl ErrorSearchRecord {
    fn into_hit(self) -> Result<ErrorSearchHit> {
        let loss = -self.loss_key;
        Ok(ErrorSearchHit {
            source_hash: self
                .source_hash
                .try_into()
                .map_err(|_| anyhow::anyhow!("Invalid XG source hash"))?,
            match_name: self.match_name,
            player: self.player,
            row: ReviewRow {
                target: if self.before_roll {
                    ReviewTarget::BeforeRoll(self.event_id)
                } else {
                    ReviewTarget::Played(self.event_id)
                },
                kind: if self.kind == 0 {
                    ReviewKind::Cube
                } else {
                    ReviewKind::Checker
                },
                game_no: self.game_no,
                move_no: self.move_no,
                checker_ply: self.checker_ply,
                player: self.player_color,
                notation: if self.before_roll {
                    "no double".into()
                } else {
                    self.notation
                },
                equity_loss: Some(loss),
                severity: Some(ErrorThresholds::default().classify(loss)),
            },
        })
    }
}

const SQLITE_PAGE: &str =
    "SELECT e.id,r.source_hash,coalesce(nullif(md.display_name,''),m.filename),
    CASE json_extract(e.data,'$.player') WHEN 0 THEN m.white ELSE m.black END,
    json_extract(e.data,'$.player'),r.game_no,r.move_no,json_extract(p.position,'$.ply'),
    json_extract(e.data,'$.notation'),r.kind,r.kind=0 AND e.kind='checker',r.loss_key
    FROM review_errors r JOIN match_moves e ON e.id=r.move_id
    JOIN matches m ON m.id=e.match_uuid LEFT JOIN match_details md ON md.match_id=m.id
    LEFT JOIN decisions p ON p.id=e.position_uuid
    WHERE r.player_name=?1 AND (?2 IS NULL OR r.kind=?2) AND m.collection_only=0
      AND (r.loss_key,r.source_hash,r.game_no,r.move_no,r.kind)>(?3,?4,?5,?6,?7)
    ORDER BY r.loss_key,r.source_hash,r.game_no,r.move_no,r.kind LIMIT ?8";

fn sqlite_page(
    db: &Connection,
    player: &str,
    kind: Option<i32>,
    after: ErrorSearchCursor,
) -> Result<Vec<ErrorSearchRecord>> {
    let rows = db
        .prepare_cached(SQLITE_PAGE)?
        .query_map(
            params![
                player,
                kind,
                after.loss_key,
                after.source_hash,
                after.game_no,
                after.move_no,
                after.kind,
                PAGE_SIZE + 1
            ],
            |r| {
                Ok(ErrorSearchRecord {
                    event_id: Uuid::from_bytes(r.get(0)?),
                    source_hash: r.get(1)?,
                    match_name: r.get(2)?,
                    player: r.get(3)?,
                    player_color: r.get(4)?,
                    game_no: r.get(5)?,
                    move_no: r.get(6)?,
                    checker_ply: r.get(7)?,
                    notation: r.get(8)?,
                    kind: r.get(9)?,
                    before_roll: r.get(10)?,
                    loss_key: r.get(11)?,
                })
            },
        )?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

// The opt-in PostgreSQL reviewer reads the native recurring-mistakes index.
// A source hash gives both editions the same ordering for exactly tied losses.
async fn postgres_page(
    pool: &sqlx::PgPool,
    player: &str,
    kind: Option<i32>,
    after: ErrorSearchCursor,
) -> Result<Vec<ErrorSearchRecord>> {
    let rows = sqlx::query_as(
        "SELECT e.id AS event_id,decode(m.sha256,'hex') AS source_hash,
            coalesce(nullif(m.display_name,''),m.filename) AS match_name,
            CASE e.player WHEN 0 THEN m.white ELSE m.black END AS player, e.player AS player_color,
            e.game_no,e.move_no,p.ply AS checker_ply,e.notation,
            (d.question_kind='checker')::int AS kind,
            d.question_kind<>'checker' AND e.kind='checker' AS before_roll,
            -d.equity_loss AS loss_key
         FROM decision_index d JOIN matches m ON m.id=d.match_id
         JOIN match_moves e ON (e.match_uuid,e.game_no,e.move_no)=(m.id,d.game_no,d.decision_no)
         LEFT JOIN positions p ON p.id=e.position_uuid
         WHERE d.player_name=$1 AND ($2::int IS NULL OR (d.question_kind='checker')::int=$2)
           AND d.equity_loss >= $3 AND NOT m.collection_only AND m.format='xg'
           AND m.database_id=(SELECT id FROM databases WHERE is_default)
           AND d.hit->'reference' ? 'imported_analysis_id'
           AND (-d.equity_loss,decode(m.sha256,'hex'),e.game_no,e.move_no,(d.question_kind='checker')::int)
                >($4,$5,$6,$7,$8)
         ORDER BY loss_key,source_hash,e.game_no,e.move_no,kind LIMIT $9",
    )
    .bind(player).bind(kind).bind(ErrorThresholds::default().questionable)
    .bind(after.loss_key).bind(after.source_hash.as_slice()).bind(after.game_no)
    .bind(after.move_no).bind(after.kind).bind((PAGE_SIZE + 1) as i64)
    .fetch_all(pool).await?;
    Ok(rows)
}

pub(super) struct ErrorProjection {
    event: Uuid,
    kind: ReviewKind,
    player: usize,
    game_no: i32,
    move_no: i32,
    loss: f64,
}

pub(super) fn project(
    event: &StoredMove,
    record: &ImportedAnalysisData,
    ply: Option<i32>,
    games: &[MatchGame],
) -> Option<ErrorProjection> {
    let source = imported_projection::source_move(event, ply)?;
    let cube_enabled = games
        .iter()
        .find(|g| g.game_no == event.game_no)
        .and_then(|g| g.cube_enabled);
    let projected = imported_projection::project(
        record,
        &source,
        event.match_uuid,
        event.position_uuid,
        MatchFormat::Xg,
        cube_enabled,
    )?;
    let loss = projected.decision.equity_loss;
    if ErrorThresholds::default().classify(loss) == MoveSeverity::None {
        return None;
    }
    Some(ErrorProjection {
        event: event.id,
        kind: if record.kind == "checker" {
            ReviewKind::Checker
        } else {
            ReviewKind::Cube
        },
        player: usize::try_from(event.player).ok()?,
        game_no: event.game_no,
        move_no: event.move_no,
        loss,
    })
}

pub(super) fn insert(
    tx: &Transaction<'_>,
    errors: &[ErrorProjection],
    players: &[String; 2],
    hash: &[u8],
) -> Result<()> {
    let players = players
        .each_ref()
        .map(|player| player.trim().to_lowercase());
    let mut statement = tx.prepare_cached(
        "INSERT INTO review_errors(move_id,kind,player_name,loss_key,source_hash,game_no,move_no)
         VALUES(?,?,?,?,?,?,?) ON CONFLICT(move_id,kind) DO NOTHING",
    )?;
    for row in errors {
        statement.execute(params![
            row.event.as_bytes(),
            kind_key(row.kind),
            players[row.player],
            -row.loss,
            hash,
            row.game_no,
            row.move_no
        ])?;
    }
    Ok(())
}

pub(super) fn migrate(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("error_search.sql"))?;
    let mut matches =
        tx.prepare("SELECT id,white,black,games,hash FROM matches WHERE collection_only=0")?;
    let mut catalog = tx.prepare(
        "SELECT a.data,e.data,json_extract(d.position,'$.ply')
         FROM imported_analyses a JOIN match_moves e
           ON (e.match_uuid,e.game_no,e.move_no)=(a.match_uuid,a.game_no,a.source_move_no)
           AND a.position_uuid IS e.position_uuid
         LEFT JOIN decisions d ON d.id=e.position_uuid
         WHERE a.match_uuid=? ORDER BY a.source_ordinal",
    )?;
    let mut matches = matches.query([])?;
    while let Some(row) = matches.next()? {
        let id: [u8; 16] = row.get(0)?;
        let players = [row.get(1)?, row.get(2)?];
        let games: Vec<MatchGame> = serde_json::from_str(&row.get::<_, String>(3)?)?;
        let hash: Vec<u8> = row.get(4)?;
        let mut rows = catalog.query([id])?;
        let mut errors = Vec::new();
        while let Some(row) = rows.next()? {
            let record = serde_json::from_str(&row.get::<_, String>(0)?)?;
            let event = serde_json::from_str(&row.get::<_, String>(1)?)?;
            errors.extend(project(&event, &record, row.get(2)?, &games));
        }
        insert(tx, &errors, &players, &hash)?;
    }
    Ok(())
}
