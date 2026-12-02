use super::{Decision, DecisionLibrary};
use crate::{
    configuration::ErrorThresholds,
    domain_error::DomainError,
    import::MatchFormat,
    imported_analysis::ImportedAnalysisData,
    model::{MatchGame, MoveSeverity},
    move_catalog::StoredMove,
    recurring_mistakes::imported_projection,
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

/// Keep pre-roll cube evaluations ahead of their checker play at the same event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReviewKind {
    Cube,
    Checker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewTarget {
    Played(Uuid),
    BeforeRoll(Uuid),
}

impl ReviewTarget {
    pub fn is_before_roll(self) -> bool {
        matches!(self, Self::BeforeRoll(_))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReviewFilter {
    pub kind: Option<ReviewKind>,
    pub player: Option<i32>,
    pub errors_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReviewCursor(i32, i32, ReviewKind);

#[derive(Debug)]
pub struct ReviewRow {
    pub target: ReviewTarget,
    pub kind: ReviewKind,
    pub game_no: i32,
    pub move_no: i32,
    pub checker_ply: Option<i32>,
    pub player: i32,
    pub notation: String,
    pub equity_loss: Option<f64>,
    pub severity: Option<MoveSeverity>,
}

#[derive(Debug)]
pub struct ReviewPage {
    pub items: Vec<ReviewRow>,
    /// Reuse with the same match and filter.
    pub next: Option<ReviewCursor>,
}

impl DecisionLibrary {
    pub async fn review_page(
        &self,
        match_id: Uuid,
        filter: ReviewFilter,
        after: Option<ReviewCursor>,
    ) -> Result<ReviewPage> {
        let Self::Sqlite(db) = self else {
            anyhow::bail!("This decision list requires standalone SQLite");
        };
        ensure!(
            matches!(filter.player, None | Some(0 | 1)),
            "Invalid player"
        );
        db.read(move |db| read_page(&db, match_id, filter, after))
            .await
    }

    pub async fn open_review_target(&self, target: ReviewTarget) -> Result<Decision> {
        let id = match target {
            ReviewTarget::Played(id) => return self.event(id).await,
            ReviewTarget::BeforeRoll(id) => id,
        };
        let mut decision = self.event(id).await?;
        ensure!(decision.source_available, "Source match deleted");
        let ply = decision.checker.as_ref().map(|position| position.ply);
        let source = imported_projection::source_move(&decision.played, ply)
            .context("Pre-roll source unavailable")?;
        let board =
            imported_projection::review_position(&source, decision.played.match_uuid, None, true)
                .context("Pre-roll board unavailable")?;
        decision.analysis.retain(|record| record.kind == "cube");
        ensure!(
            decision.checker.is_some() && !decision.analysis.is_empty(),
            "Pre-roll analysis unavailable"
        );
        decision.target = target;
        decision.checker = None;
        decision.played.kind = "cube".into();
        decision.played.notation = "no double".into();
        decision.played.gnubg_match_id = board.gnubg_match_id;
        decision.played.dice = board.dice;
        decision.played.position_uuid = None;
        decision.comment.clear();
        decision.version = 0;
        decision.saved = false;
        Ok(decision)
    }
}

const PAGE_SIZE: usize = 15;
const EVENT_BATCH: usize = 64;

fn read_page(
    db: &Connection,
    match_id: Uuid,
    filter: ReviewFilter,
    after: Option<ReviewCursor>,
) -> Result<ReviewPage> {
    let snapshot = db.unchecked_transaction()?;
    let games: String = snapshot
        .query_row(
            "SELECT games FROM matches WHERE id=? AND collection_only=0",
            [match_id.as_bytes()],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(DomainError::missing)?;
    let games: Vec<MatchGame> = serde_json::from_str(&games)?;
    // The XG converter emits one checker and one cube record per event at most.
    // Fetch both alongside the source event in bounded, indexed batches.
    let mut statement = snapshot.prepare(
        "SELECT e.data,json_extract(d.position,'$.ply'),
                (SELECT a.data FROM imported_analyses a
                 WHERE (a.match_uuid,a.game_no,a.source_move_no)=(e.match_uuid,e.game_no,e.move_no)
                   AND a.position_uuid IS e.position_uuid AND json_extract(a.data,'$.kind')=e.kind
                 ORDER BY a.source_ordinal LIMIT 1),
                (SELECT a.data FROM imported_analyses a
                 WHERE (a.match_uuid,a.game_no,a.source_move_no)=(e.match_uuid,e.game_no,e.move_no)
                   AND a.position_uuid IS e.position_uuid AND e.kind='checker'
                   AND json_extract(a.data,'$.kind')='cube' ORDER BY a.source_ordinal LIMIT 1)
         FROM match_moves e LEFT JOIN decisions d ON d.id=e.position_uuid
         WHERE e.match_uuid=?1 AND (e.game_no,e.move_no)>=(?2,?3)
           AND e.kind IN ('checker','cube') AND (?4 IS NULL OR json_extract(e.data,'$.player')=?4)
           AND (NOT ?5 OR e.kind='checker')
         ORDER BY e.game_no,e.move_no LIMIT ?6",
    )?;
    let (mut game, mut event_no) = after.map_or((1, 1), |cursor| (cursor.0, i64::from(cursor.1)));
    let thresholds = ErrorThresholds::default();
    let mut items = Vec::new();
    loop {
        let mut rows = statement.query(params![
            match_id.as_bytes(),
            game,
            event_no,
            filter.player,
            filter.kind == Some(ReviewKind::Checker),
            EVENT_BATCH
        ])?;
        let mut scanned = 0;
        while let Some(row) = rows.next()? {
            scanned += 1;
            let event: StoredMove = serde_json::from_str(&row.get::<_, String>(0)?)?;
            let ply = row.get(1)?;
            let played_kind = if event.kind == "checker" {
                ReviewKind::Checker
            } else {
                ReviewKind::Cube
            };
            let cube_enabled = games
                .iter()
                .find(|g| g.game_no == event.game_no)
                .and_then(|g| g.cube_enabled);
            let source = imported_projection::source_move(&event, ply);
            for (kind, column, preview) in [(ReviewKind::Cube, 3, true), (played_kind, 2, false)] {
                let cursor = ReviewCursor(event.game_no, event.move_no, kind);
                if after.is_some_and(|after| cursor <= after)
                    || filter.kind.is_some_and(|wanted| wanted != kind)
                {
                    continue;
                }
                let record = row.get::<_, Option<String>>(column)?;
                let projection =
                    if let (Some(data), Some(source)) = (record.as_deref(), source.as_ref()) {
                        let record: ImportedAnalysisData = serde_json::from_str(data)?;
                        imported_projection::project(
                            &record,
                            source,
                            match_id,
                            event.position_uuid,
                            MatchFormat::Xg,
                            cube_enabled,
                        )
                    } else {
                        None
                    };
                let equity_loss = projection.map(|p| p.decision.equity_loss);
                let severity = equity_loss.map(|loss| thresholds.classify(loss));
                // Only an evaluated missed-double opportunity gets a distinct
                // pre-roll row. Played events remain browsable without a grade.
                if (preview && equity_loss.is_none())
                    || (filter.errors_only
                        && severity.is_none_or(|grade| grade == MoveSeverity::None))
                {
                    continue;
                }
                if items.len() == PAGE_SIZE {
                    let last: &ReviewRow = &items[PAGE_SIZE - 1];
                    return Ok(ReviewPage {
                        next: Some(ReviewCursor(last.game_no, last.move_no, last.kind)),
                        items,
                    });
                }
                items.push(ReviewRow {
                    target: if preview {
                        ReviewTarget::BeforeRoll(event.id)
                    } else {
                        ReviewTarget::Played(event.id)
                    },
                    kind,
                    game_no: event.game_no,
                    move_no: event.move_no,
                    checker_ply: ply,
                    player: event.player,
                    notation: if preview {
                        "no double".into()
                    } else {
                        event.notation.clone()
                    },
                    equity_loss,
                    severity,
                });
            }
            game = event.game_no;
            event_no = i64::from(event.move_no) + 1;
        }
        if scanned < EVENT_BATCH {
            return Ok(ReviewPage { items, next: None });
        }
    }
}
