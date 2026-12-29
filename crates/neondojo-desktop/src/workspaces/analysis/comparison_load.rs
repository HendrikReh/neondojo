use super::{
    AnalysisDetailTab, AnalysisWorkspace, CheckerCandidate, CompareEngineSlot, DesktopAppContext,
    EngineView, ReviewView, TokioBridge, extract_candidates,
};
use crate::i18n::{current_locale, format_domain_error, format_task_interruption};
use gpui_kit::{Context, Task, Window};

#[derive(Default)]
pub(super) struct ComparisonLoad {
    /// The requested sources, kept after completion to reuse the matrix when returning to the tab.
    sources: Option<[Option<String>; CompareEngineSlot::COUNT]>,
    pub(super) task: Option<Task<()>>,
    pub(super) error: Option<String>,
}

impl AnalysisWorkspace {
    pub(super) fn load_visible_comparison(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab != AnalysisDetailTab::Review
            || self.review_view != ReviewView::Engine(EngineView::Compare)
            || self.position_result_loading
            || self.catalog_loading
        {
            return;
        }
        let Some(pos) = self.active_position() else {
            return;
        };
        let sources = self.effective_compare_ids(pos);
        if self.comparison.sources.as_ref() == Some(&sources) {
            return;
        }
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let (position_id, player, epoch) = (pos.id, pos.player, self.position_epoch);
        let analysis_id = self.catalog_selected_id.clone();
        let mut missing = sources.clone();
        let mut slots: [Vec<CheckerCandidate>; CompareEngineSlot::COUNT] = Default::default();
        if let Some(primary) = self.active_position_result() {
            for slot in CompareEngineSlot::ALL {
                let i = slot as usize;
                if missing[i].as_deref() == Some(primary.analysis_id.as_str()) {
                    slots[i] = extract_candidates(primary, player, Some(slot));
                    missing[i] = None;
                }
            }
        }
        if self
            .preview
            .candidate
            .as_ref()
            .is_some_and(|c| c.comparison.is_some())
        {
            self.preview.reset();
            self.sync_board(cx);
        }
        self.compare_slots = slots;
        self.comparison = ComparisonLoad {
            sources: Some(sources.clone()),
            ..Default::default()
        };
        if missing.iter().all(Option::is_none) {
            return;
        }
        let locale = current_locale(cx);
        let read = TokioBridge::read(cx, move || async move {
            let mut loaded = Vec::new();
            let mut errors = Vec::new();
            use futures_util::{StreamExt, stream};
            let mut reads = stream::iter(
                CompareEngineSlot::ALL
                    .into_iter()
                    .zip(missing)
                    .filter_map(|(slot, id)| id.map(|id| (slot, id))),
            )
            .map(|(slot, id)| {
                let facade = facade.clone();
                async move {
                    (
                        slot,
                        facade
                            .get_position_analysis_result(position_id, Some(&id))
                            .await,
                    )
                }
            })
            .buffered(3);
            while let Some((slot, result)) = reads.next().await {
                match result {
                    Ok(Some(result)) => {
                        loaded.push((slot, extract_candidates(&result, player, Some(slot))))
                    }
                    Ok(None) => {}
                    Err(error) => errors.push(format!(
                        "{}: {}",
                        slot.label(),
                        format_domain_error(locale, &error)
                    )),
                }
            }
            (loaded, errors)
        });
        self.comparison.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |ws, cx| {
                if !ws.accepts_position_result(epoch, position_id, analysis_id.as_deref())
                    || ws.comparison.sources.as_ref() != Some(&sources)
                {
                    return;
                }
                ws.comparison.task = None;
                match result {
                    Ok((loaded, errors)) => {
                        for (slot, candidates) in loaded {
                            ws.compare_slots[slot as usize] = candidates;
                        }
                        if !errors.is_empty() {
                            ws.comparison.error = Some(errors.join(" · "));
                        }
                    }
                    Err(error) => {
                        ws.comparison.error = Some(format_task_interruption(locale, &error))
                    }
                }
                if ws.comparison.error.is_some() {
                    ws.comparison.sources = None;
                }
                cx.notify();
            });
        }));
    }
}
