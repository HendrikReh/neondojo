//! Only the focused match needs games, warning text and review decisions.
use super::*;
use neondojo::{
    analysis_statistics::catalog::{CatalogStatisticsQuery, MatchAnalysisStatistics},
    databases::{MatchEdit, MatchEditTarget, ReviewState},
    domain_error::DomainError,
    model::{ImportWarning, MatchGame},
    review_decisions::{ReviewDecision, ReviewQuery},
};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Key {
    id: Uuid,
    source: i64,
    version: i64,
    analysis: Option<String>,
    revision: Option<String>,
    status: Option<String>,
    phase: Option<String>,
    warnings: i32,
    locale: Locale,
}
impl Key {
    fn new(m: &DatabaseMatch, locale: Locale) -> Self {
        Self {
            id: m.id,
            source: m.source_revision,
            version: m.version,
            analysis: m.analysis_id.clone(),
            revision: m.analysis_revision.clone(),
            status: m.analysis_status.clone(),
            phase: m.play_phase.clone(),
            warnings: m.import_warning_count,
            locale,
        }
    }
}

#[derive(Default)]
pub(super) struct Details {
    pub games: Vec<MatchGame>,
    pub warnings: Vec<ImportWarning>,
    pub stats: Option<MatchAnalysisStatistics>,
    pub worst: Vec<ReviewDecision>,
    pub errors: Vec<String>,
}

async fn worst(facade: &BackendFacade, key: &Key) -> Result<Vec<ReviewDecision>, DomainError> {
    let mut query = ReviewQuery {
        analysis_id: key.analysis.clone(),
        errors_only: true,
        limit: Some(100),
        ..Default::default()
    };
    let mut top = Vec::new();
    loop {
        let page = facade.list_review_decisions(key.id, query.clone()).await?;
        top.extend(
            page.items
                .into_iter()
                .filter(|d| d.decision.equity_loss > 0.),
        );
        top.sort_by(|a, b| b.decision.equity_loss.total_cmp(&a.decision.equity_loss));
        top.truncate(3);
        if page.next_cursor.is_none() {
            return Ok(top);
        }
        query.after = page.next_cursor;
    }
}

impl Details {
    async fn read(facade: BackendFacade, key: Key, allow_analysis: bool) -> Self {
        let mut detail = Self::default();
        let mut error = |e: DomainError| detail.errors.push(format_domain_error(key.locale, &e));
        let (games, warnings) = tokio::join!(facade.match_games(key.id), async {
            if key.warnings > 0 {
                facade.match_import_warnings(key.id).await
            } else {
                Ok(vec![])
            }
        });
        match games {
            Ok(v) => detail.games = v,
            Err(e) => error(e),
        }
        match warnings {
            Ok(v) => detail.warnings = v,
            Err(e) => error(e),
        }
        if allow_analysis && key.analysis.is_some() {
            let (stats, top) = tokio::join!(
                facade.get_match_statistics(
                    key.id,
                    CatalogStatisticsQuery {
                        analysis_id: key.analysis.clone(),
                        game_no: None
                    }
                ),
                worst(&facade, &key)
            );
            match stats {
                Ok(v) => detail.stats = Some(v),
                Err(e) => error(e),
            }
            match top {
                Ok(v) => detail.worst = v,
                Err(e) => error(e),
            }
        }
        detail
    }
}

impl LibraryWorkspace {
    pub(super) fn stop_inspector(&mut self) {
        self._inspector_task = None;
        self.inspector_epoch = self.inspector_epoch.wrapping_add(1);
        self.inspector_match_id = None;
        self.inspector_loading = false;
        self.details = Rc::default();
    }
    pub(super) fn load_inspector_details(&mut self, match_id: Uuid, cx: &mut Context<Self>) {
        self.stop_inspector();
        self.inspector_match_id = Some(match_id);
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let Some(row) = self.focused_match().filter(|m| m.id == match_id) else {
            return;
        };
        let allow_analysis = can_analyze_match(row);
        let key = Key::new(row, current_locale(cx));
        if let Some(ix) = self.detail_cache.iter().position(|(k, _)| *k == key)
            && let Some(entry) = self.detail_cache.remove(ix)
        {
            self.details = entry.1.clone();
            self.detail_cache.push_front(entry);
            return;
        }
        let epoch = self.inspector_epoch;
        self.inspector_loading = true;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let request = key.clone();
        self._inspector_task = Some(TokioBridge::read(cx, move || async move {
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            let _ = tx.send(Details::read(facade, request, allow_analysis).await);
        }));
        cx.spawn(async move |this, cx| {
            let detail = rx.await.unwrap_or_else(|_| Details {
                errors: vec![task_interrupted_message(key.locale)],
                ..Default::default()
            });
            let _ = this.update(cx, |ws, cx| {
                if ws.inspector_epoch != epoch {
                    return;
                }
                ws.inspector_loading = false;
                ws.details = Rc::new(detail);
                if ws.details.errors.is_empty()
                    && !matches!(key.status.as_deref(), Some("running" | "queued"))
                {
                    ws.detail_cache.push_front((key, ws.details.clone()));
                    ws.detail_cache.truncate(8);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn set_review_state(
        &mut self,
        targets: Vec<MatchEditTarget>,
        state: ReviewState,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let task = TokioBridge::write(cx, move || async move {
            facade
                .edit_matches(
                    targets,
                    MatchEdit {
                        review_state: Some(state),
                        ..Default::default()
                    },
                )
                .await
        });
        cx.spawn(async move |this, cx| {
            let Ok(result) = task.await else { return };
            let _ = this.update(cx, |ws, cx| {
                match result {
                    Ok(ids) => {
                        ws.selection.reviewed(&ids, state);
                        ws.on_library_mutation_completed(ChangedMatches::Some(ids), cx);
                    }
                    Err(e) => ws.action_notice = Some(format_domain_error(current_locale(cx), &e)),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// Comparisons are opt-in. The task only retains display summaries, never all decisions.
#[derive(Default)]
pub(super) struct Comparison {
    epoch: u64,
    task: Option<ReadTask<()>>,
    rows: Vec<(Key, String)>,
}

impl Comparison {
    pub(super) fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.task = None;
        self.rows.clear();
    }
    pub(super) fn busy(&self) -> bool {
        self.task.is_some()
    }
    pub(super) fn label(&self, row: &DatabaseMatch, locale: Locale) -> Option<&str> {
        let key = Key::new(row, locale);
        self.rows
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, text)| text.as_str())
    }
}

fn describe_losses(s: &MatchAnalysisStatistics, games: i64, locale: Locale) -> String {
    let t = |key| I18n::t(locale, "library", key);
    let Some(summary) = s.summary.as_ref() else {
        return "—".into();
    };
    let depth = summary
        .recorded_depth
        .clone()
        .or_else(|| summary.plies.map(|p| format!("{p}-ply")))
        .unwrap_or_else(|| "—".into());
    let source = if s
        .analysis_id
        .as_deref()
        .is_some_and(|id| id.starts_with("imported:"))
    {
        t("importedFile")
    } else {
        t("localSource")
    };
    let mut label = format!(
        "{source} · {} {depth} · {} {}/{}",
        summary.engine,
        t("coverageMoves"),
        summary.analyzed_moves,
        summary.total_moves
    );
    if !super::inspector::complete(summary)
        || i64::from(summary.total_games) != games
        || s.needs_cube_rule_reanalysis
    {
        label.push_str(&format!(" · {}", t("partial")));
        return label;
    }
    let decimal = |v| neondojo_i18n::format_decimal(locale, v, 3, 3);
    for (p, side) in summary.players.iter().zip(["white", "black"]) {
        label.push_str(&format!(
            " · {} {} {} / {} {}",
            t(side),
            t("checkerLoss"),
            decimal(p.checker_equity_loss),
            t("cubeLoss"),
            decimal(p.cube_equity_loss)
        ));
    }
    label
}

impl LibraryWorkspace {
    pub(super) fn compare_losses(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let cancel = self.comparison.busy();
        self.comparison.clear();
        cx.notify();
        if cancel {
            return;
        }
        let epoch = self.comparison.epoch;
        let locale = current_locale(cx);
        let rows = self
            .selection
            .items()
            .iter()
            .filter(|m| can_analyze_match(m) && m.analysis_id.is_some())
            .map(|m| (Key::new(m, locale), m.game_count))
            .collect::<Vec<_>>();
        let (tx, mut rx) = tokio::sync::mpsc::channel(2);
        self.comparison.task = Some(TokioBridge::read(cx, move || async move {
            for (key, games) in rows {
                let query = CatalogStatisticsQuery {
                    analysis_id: key.analysis.clone(),
                    game_no: None,
                };
                let label = match facade.get_match_statistics(key.id, query).await {
                    Ok(s) => describe_losses(&s, games, locale),
                    Err(e) => format_domain_error(locale, &e),
                };
                if tx.send((key, label)).await.is_err() {
                    break;
                }
            }
        }));
        cx.spawn(async move |this, cx| {
            while let Some(row) = rx.recv().await {
                let _ = this.update(cx, |ws, cx| {
                    if ws.comparison.epoch == epoch {
                        ws.comparison.rows.push(row);
                        cx.notify();
                    }
                });
            }
            let _ = this.update(cx, |ws, cx| {
                if ws.comparison.epoch == epoch {
                    ws.comparison.task = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
