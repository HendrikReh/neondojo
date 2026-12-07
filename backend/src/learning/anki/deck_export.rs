use super::{super::*, apkg};

pub(in crate::learning) async fn build_deck_package(
    state: &AppState,
    id: Uuid,
    query: ExportQuery,
) -> ApiResult<Vec<u8>> {
    let locale = query.locale.unwrap_or(ConfigurationLocale::De);
    let permit = state
        .anki_limits
        .exports
        .clone()
        .try_acquire_owned()
        .map_err(|_| {
            ApiError(
                StatusCode::TOO_MANY_REQUESTS,
                "Two exports are already in progress".into(),
            )
        })?;
    {
            let super::sqlite::ExportSnapshot { name, cards, order } =
                super::sqlite::export_cards(state.library(), id).await?;
            let (mut prepared, permit) = tokio::task::spawn_blocking(move || {
                apkg::prepare(cards, locale).map(|prepared| (prepared, permit))
            })
            .await
            .map_err(anyhow::Error::from)??;
            let exports = prepared
                .iter()
                .map(|card| (card.id, card.fingerprint(), card.modified))
                .collect();
            let modified = super::sqlite::record_exports(state.library(), order, exports).await?;
            for (card, modified) in prepared.iter_mut().zip(modified) {
                card.modified = modified;
            }
            package(id, name, prepared, permit).await
        }
}

async fn package(
    id: Uuid,
    name: String,
    prepared: Vec<apkg::ExportCard>,
    permit: tokio::sync::OwnedSemaphorePermit,
) -> ApiResult<Vec<u8>> {
    Ok(tokio::task::spawn_blocking(move || {
        // Cancellation of the HTTP request must not release the CPU slot before ZIP work ends.
        let _permit = permit;
        apkg::build(id, &name, &prepared)
    })
    .await
    .map_err(anyhow::Error::from)??)
}
