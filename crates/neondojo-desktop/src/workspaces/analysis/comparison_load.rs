use super::{
    AnalysisDetailTab, AnalysisWorkspace, CheckerCandidate, CheckerSubTab, CompareEngineSlot,
    DesktopAppContext, TokioBridge, extract_candidates, run_facade,
};
use gpui_kit::{Context, Task, Window};

#[derive(Default)]
pub(super) struct ComparisonLoad {
    /// The requested sources, kept after completion to reuse the matrix when returning to the tab.
    sources: Option<[Option<String>; 3]>,
    pub(super) task: Option<Task<()>>,
    pub(super) error: Option<String>,
}

impl AnalysisWorkspace {
    pub(super) fn load_visible_comparison(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab != AnalysisDetailTab::Overview
            || self.checker_subtab != CheckerSubTab::Compare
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
        let mut slots: [Vec<CheckerCandidate>; 3] = Default::default();
        if let Some(primary) = &self.position_result {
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
        let read = TokioBridge::spawn_read(cx, async move {
            run_facade(move || async move {
                let mut loaded = Vec::new();
                let mut errors = Vec::new();
                for (slot, id) in CompareEngineSlot::ALL.into_iter().zip(missing) {
                    let Some(id) = id else { continue };
                    match facade
                        .get_position_analysis_result(position_id, Some(&id))
                        .await
                    {
                        Ok(Some(result)) => {
                            loaded.push((slot, extract_candidates(&result, player, Some(slot))))
                        }
                        Ok(None) => {}
                        Err(error) => errors.push(format!("{}: {error}", slot.label())),
                    }
                }
                Ok((loaded, errors))
            })
            .await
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
                    Ok(Ok((loaded, errors))) => {
                        for (slot, candidates) in loaded {
                            ws.compare_slots[slot as usize] = candidates;
                        }
                        if !errors.is_empty() {
                            ws.comparison.error = Some(errors.join(" · "));
                        }
                    }
                    Ok(Err(error)) => ws.comparison.error = Some(error.to_string()),
                    Err(error) => ws.comparison.error = Some(error.to_string()),
                }
                if ws.comparison.error.is_some() {
                    ws.comparison.sources = None;
                }
                cx.notify();
            });
        }));
    }
}
