use super::*;
use crate::domain_error::ErrorKind;

pub(super) fn conflict(message: &str) -> DomainError {
    DomainError::new(ErrorKind::Conflict, message)
}

pub(crate) async fn check_analysis_readiness(
    s: &AppState,
    input: crate::learning::AddPositions,
) -> Result<PositionAnalysisReadiness, crate::domain_error::DomainError> {
    let mut ids = input.validated_ids()?;
    let mut seen = BTreeSet::new();
    ids.retain(|id| seen.insert(*id));
    let resolved = crate::learning::saved_position_cards_on_library(s.library(), &ids).await?;
    let mut result = PositionAnalysisReadiness {
        analysis_required: 0,
        unavailable: 0,
        first_analysis_required: None,
    };
    for id in ids {
        match resolved.get(&id) {
            None => result.unavailable += 1,
            Some(None) => {
                result.analysis_required += 1;
                result.first_analysis_required.get_or_insert(id);
            }
            Some(Some(_)) => {}
        }
    }
    Ok(result)
}
