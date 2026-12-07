use super::*;

mod sqlite;
#[cfg(test)]
pub(crate) use sqlite::explain;


pub(super) const NOTE_SCOPE: &str = "(a.match_uuid=p.match_uuid OR a.position_uuid=p.id OR a.game_uuid=g.id OR a.move_uuid IN (SELECT mv.id FROM match_moves mv WHERE mv.position_uuid=p.id AND mv.match_uuid=p.match_uuid AND mv.game_no=p.game_no AND mv.kind='checker'))";



// A global-library cursor must never resume inside the explicit saved collection.
pub(super) const CURSOR_SCOPE: &str = "saved-positions-v1:";

// Matches learning::card_signature; source occurrence UUIDs can differ for one shared card.
pub(super) const CHECKER_SIGNATURE: &str = crate::learning::card_signature_sql!(
    "p.position_id",
    "p.gnubg_match_id",
    "'checker'",
    "g.cube_enabled IS FALSE"
);



// Read the same chosen catalog entry as card creation. A missing result in the
// selected scope never exposes an older hint or another engine's match result.




pub(crate) async fn search_saved_positions(
    s: &AppState,
    filters: PositionFilterDefinition,
    after: Option<String>,
    page: Option<i64>,
    limit: Option<i64>,
) -> Result<PositionBrowserPage, crate::domain_error::DomainError> {
    let filters = filters.validate()?;
    let limit = limit.unwrap_or(25);
    if !(1..=100).contains(&limit) {
        return Err(crate::domain_error::DomainError::invalid(
            "limit must be 1–100",
        ));
    }
    let offset = crate::search::page_offset(page, after.is_some(), limit)?;
    {
            sqlite::search(s.library(), filters, after, limit, offset).await
        }
}

fn anchor_missing() -> crate::domain_error::DomainError {
    crate::domain_error::DomainError::invalid(
        "Position cursor anchor no longer matches the filters",
    )
}

/// The order, cursor scope and anchor of one browse request, shared by both
/// stores.
pub(super) struct BrowsePlan {
    scope: String,
    pub(super) direction: &'static str,
    pub(super) anchor: Option<Uuid>,
}

impl BrowsePlan {
    /// Check the cursor `after` against `filters`.
    pub(super) fn new(
        filters: &PositionFilterDefinition,
        after: Option<String>,
    ) -> Result<Self, crate::domain_error::DomainError> {
        let scope = format!(
            "{CURSOR_SCOPE}{:x}",
            Sha256::digest(serde_json::to_vec(filters).map_err(anyhow::Error::from)?)
        );
        let anchor = match after {
            Some(after) => {
                let cursor: TableCursor = crate::cursor::decode(
                    &after,
                    crate::cursor::DEFAULT_MAX_LEN,
                    "Invalid position cursor",
                )?;
                if cursor.scope != scope {
                    return Err(crate::domain_error::DomainError::invalid(
                        "Cursor does not match the position filters and sort",
                    ));
                }
                Some(cursor.anchor)
            }
            None => None,
        };
        Ok(Self {
            scope,
            direction: browse_direction(filters),
            anchor,
        })
    }

    /// The hits of at most `limit + 1` page rows, and the cursor after them
    /// when there are more.
    pub(super) fn page(
        &self,
        mut rows: Vec<PageRow>,
        limit: i64,
        thresholds: &crate::configuration::ErrorThresholds,
    ) -> Result<(Vec<PositionBrowserHit>, Option<String>), crate::domain_error::DomainError> {
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let mut items = Vec::with_capacity(rows.len());
        let mut next_cursor = None;
        for row in rows {
            let position = row.position;
            if more {
                let cursor_payload = TableCursor {
                    scope: self.scope.clone(),
                    anchor: position.id,
                };
                next_cursor = Some(crate::cursor::encode(&cursor_payload)?);
            }
            let job_id = row.job_id;
            let native_error = row.equity_loss.map(|loss| PositionNativeError {
                job_id,
                analysis_id: job_id
                    .map(|id| format!("job:{id}"))
                    .unwrap_or_else(|| format!("imported:{}", position.match_uuid)),
                imported_analysis_id: row.imported_id,
                engine: row.engine.clone().unwrap_or_default(),
                plies: row.plies,
                depth: row.depth.clone(),
                equity_loss: loss,
                severity: thresholds.classify(loss),
            });
            items.push(PositionBrowserHit {
                position,
                source_available: row.source_available,
                match_info: row.match_info,
                match_no: row.match_no,
                database_id: row.database_id,
                database_name: row.database_name,
                display_name: row.display_name,
                tournament: row.tournament,
                round: row.round,
                white_score: row.white_score,
                black_score: row.black_score,
                crawford: row.crawford,
                cube_value: row.cube_value,
                cube_owner: row.cube_owner,
                tags: Vec::new(),
                notes: Vec::new(),
                card_ready: row.card_ready,
                decks: Vec::new(),
                native_error,
            });
        }
        Ok((items, next_cursor))
    }
}

/// One page row as either store reads it.
pub(super) struct PageRow {
    pub(super) position: Position,
    pub(super) white_score: Option<i32>,
    pub(super) black_score: Option<i32>,
    pub(super) crawford: Option<bool>,
    pub(super) cube_value: Option<i32>,
    pub(super) cube_owner: Option<i32>,
    pub(super) match_info: MatchSummary,
    pub(super) source_available: bool,
    pub(super) match_no: i64,
    pub(super) database_id: Uuid,
    pub(super) database_name: String,
    pub(super) display_name: String,
    pub(super) tournament: Option<String>,
    pub(super) round: Option<String>,
    pub(super) job_id: Option<Uuid>,
    pub(super) imported_id: Option<Uuid>,
    pub(super) engine: Option<String>,
    pub(super) plies: Option<i32>,
    pub(super) depth: Option<String>,
    pub(super) equity_loss: Option<f64>,
    pub(super) card_ready: bool,
}

/// Collect each hit's tags from its notes, sorted and without repeats.
pub(super) fn collect_tags(items: &mut [PositionBrowserHit]) {
    for hit in items {
        hit.tags = hit
            .notes
            .iter()
            .flat_map(|note| note.tags.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
    }
}


/// Omitted: loss descending; all other columns ascending.
pub(super) fn browse_direction(filters: &PositionFilterDefinition) -> &'static str {
    match filters
        .direction
        .unwrap_or(if filters.sort == PositionBrowserSort::Loss {
            PositionBrowserDirection::Desc
        } else {
            PositionBrowserDirection::Asc
        }) {
        PositionBrowserDirection::Asc => "ASC",
        PositionBrowserDirection::Desc => "DESC",
    }
}




