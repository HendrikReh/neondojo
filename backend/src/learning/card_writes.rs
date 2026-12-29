use super::*;

pub(crate) const NOCUBE_SIGNATURE_SUFFIX: &str = ":nocube";

/// SQL expression matching [`card_signature`], appending `:nocube` when
/// `$nocube` holds.
macro_rules! card_signature_sql {
    ($position_id:expr, $match_id:expr, $kind:expr, $nocube:expr) => {
        concat!(
            "(",
            $position_id,
            " || ':' || ",
            $match_id,
            " || ':' || ",
            $kind,
            " || CASE WHEN ",
            $nocube,
            " THEN ':nocube' ELSE '' END)"
        )
    };
}
pub(crate) use card_signature_sql;

pub(super) fn card_signature(content: &CardContent) -> String {
    decision_signature(&content.position, &content.kind)
}

pub(super) fn decision_signature(position: &crate::model::Position, kind: &str) -> String {
    let mut signature = format!(
        "{}:{}:{kind}",
        position.position_id, position.gnubg_match_id
    );
    if position.cube_enabled == Some(false) {
        signature.push_str(NOCUBE_SIGNATURE_SUFFIX);
    }
    signature
}

// Bulk selection reports unavailable historical native results explicitly, while
// retaining the existing single-source endpoint and its source priority unchanged.
pub(super) fn has_usable_checker_solution(solution: &CardSolution) -> bool {
    if let Some(decision) = &solution.decision {
        !decision.best.trim().is_empty()
            && match decision.evaluation_status.as_str() {
                "forced" => decision.equity_loss == 0.0,
                "evaluated" => {
                    decision.played_equity.is_some_and(f64::is_finite)
                        && decision.best_equity.is_some_and(f64::is_finite)
                }
                _ => false,
            }
    } else {
        solution
            .candidates
            .first()
            .is_some_and(|candidate| !candidate.notation.trim().is_empty())
    }
}

pub(super) async fn write_match_cards(
    state: &AppState,
    deck_id: Uuid,
    contents: BTreeMap<String, CardContent>,
    tags: &BTreeSet<String>,
) -> DomainResult<AddCardsResult> {
    Ok(write_cards(state, deck_id, contents, tags).await?.summary())
}

pub(super) struct CardWrite {
    pub(super) id: Uuid,
    pub(super) added: bool,
    pub(super) changed: bool,
}

pub(super) struct WrittenCards {
    pub(super) cards: BTreeMap<String, CardWrite>,
    pub(super) total: i64,
}

impl WrittenCards {
    pub(super) fn summary(&self) -> AddCardsResult {
        let added_cards: Vec<_> = self
            .cards
            .values()
            .filter(|card| card.added)
            .map(|card| card.id)
            .collect();
        let added = added_cards.len() as i64;
        AddCardsResult {
            added,
            updated: self.cards.len() as i64 - added,
            total: self.total,
            added_cards,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum CardConflictPolicy {
    UpdatePayload,
    PreserveExistingPayload,
}

pub(super) async fn write_cards(
    state: &AppState,
    deck_id: Uuid,
    unique: BTreeMap<String, CardContent>,
    tags: &BTreeSet<String>,
) -> DomainResult<WrittenCards> {
    let entries = unique
        .into_iter()
        .map(|(signature, content)| (signature, (content, tags.clone())))
        .collect();
    write_cards_with_policy(state, deck_id, entries, CardConflictPolicy::UpdatePayload).await
}

pub(super) async fn write_cards_with_policy(
    state: &AppState,
    deck_id: Uuid,
    unique: BTreeMap<String, (CardContent, BTreeSet<String>)>,
    policy: CardConflictPolicy,
) -> DomainResult<WrittenCards> {
    super::sqlite::write_cards(state.library(), deck_id, unique, policy).await
}
