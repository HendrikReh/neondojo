//! Report navigation, archive reads, assessments and board previews.

use super::*;

#[derive(Clone, Copy)]
enum AssessmentChange {
    Start,
    Cancel,
}

impl StudyWorkspace {
    /// Switches directly to the Reports sub-tab and opens the saved report for `match_id`.
    pub fn open_report_for_match(&mut self, match_id: Uuid, cx: &mut Context<Self>) {
        self.active_tab = StudyTab::Reports;
        self.reports.as_mut(cx).pending_open_match_id = Some(match_id);
        self.sync_anki_webview_visibility(cx);

        if let Some(found) = self.find_report_id_for_match(match_id, cx) {
            self.reports.as_mut(cx).pending_open_match_id = None;
            self.open_report_by_id(found, cx);
        } else {
            self.load_reports(false, cx);
        }
        cx.notify();
    }

    pub(super) fn render_report_find(
        &self,
        palette: crate::theme::NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = current_locale(cx);
        let mut bar = div()
            .h_flex()
            .items_center()
            .gap(px(8.))
            .child(I18n::t(locale, "study", "findInReport"))
            .child(div().w(px(240.)).child(
                gpui_kit::component::input::Input::new(&self.report_find_input).id("report-find"),
            ));
        if self.report_find_query.is_some() {
            bar = bar.child(format!(
                "{} / {}",
                if self.report_find_count.get() == 0 {
                    0
                } else {
                    self.report_find_current + 1
                },
                self.report_find_count.get()
            ));
        }
        for (id, previous) in [("previousMatch", true), ("nextMatch", false)] {
            bar = bar.child(
                ActionButton::new(id)
                    .label(I18n::t(locale, "study", id))
                    .disabled(self.report_find_count.get() == 0)
                    .palette(palette)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.step_report_find(previous);
                        cx.notify();
                    })),
            );
        }
        bar.child(
            ActionButton::new("close-report-find")
                .label(I18n::t(locale, "study", "closeFind"))
                .palette(palette)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.report_find_open = false;
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                })),
        )
    }

    pub(super) fn step_report_find(&mut self, backwards: bool) {
        let count = self.report_find_count.get();
        if count > 0 {
            let step = if backwards { count - 1 } else { 1 };
            self.report_find_current = (self.report_find_current + step) % count;
        }
    }

    fn find_report_id_for_match(&self, match_id: Uuid, cx: &App) -> Option<Uuid> {
        self.reports
            .read(cx)
            .reports
            .iter()
            .find(|r| {
                r.library_match_id == Some(match_id) || r.id == match_id || r.session_id == match_id
            })
            .map(|r| r.id)
    }

    pub(super) fn load_reports(&mut self, load_more: bool, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let after = if load_more {
            let Some(cursor) = self.reports.read(cx).next_cursor.clone() else {
                return;
            };
            self.reports.as_mut(cx).loading_more = true;
            Some(cursor)
        } else {
            self.reports.as_mut(cx).loading = true;
            None
        };
        self.reports.as_mut(cx).error = None;
        self.reports_load_gen = self.reports_load_gen.wrapping_add(1);
        let seq = self.reports_load_gen;
        let locale = current_locale(cx);
        cx.notify();

        let read = TokioBridge::read(cx, move || async move {
            facade
                .list_study_reports(ReportQuery {
                    limit: Some(25),
                    after,
                    group_by: Some("session".into()),
                })
                .await
        });

        self.reports_load_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.reports_load_gen != seq {
                    return;
                }
                {
                    let mut reports = ws.reports.as_mut(cx);
                    reports.loading = false;
                    reports.loading_more = false;
                }
                match res {
                    Ok(page) => {
                        if load_more {
                            ws.reports.as_mut(cx).reports.extend(page.items);
                        } else {
                            ws.reports.as_mut(cx).reports = page.items;
                        }
                        ws.reports.as_mut(cx).next_cursor = page.next_cursor;
                        let pending_mid = ws.reports.read(cx).pending_open_match_id;
                        if let Some(pending_mid) = pending_mid
                            && let Some(rid) = ws.find_report_id_for_match(pending_mid, cx)
                        {
                            ws.reports.as_mut(cx).pending_open_match_id = None;
                            ws.open_report_by_id(rid, cx);
                        }
                    }
                    Err(err) => {
                        ws.reports.as_mut(cx).error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn open_report_by_id(&mut self, report_id: Uuid, cx: &mut Context<Self>) {
        self.reports.as_mut(cx).close_open_report();
        {
            let mut reports = self.reports.as_mut(cx);
            reports.open_report_id = Some(report_id);
            reports.open_loading = true;
        }
        self.assessment_gen = self.assessment_gen.wrapping_add(1);
        self.assessment_task = None;
        let Some(facade) = Self::facade(cx) else {
            self.reports.as_mut(cx).open_loading = false;
            cx.notify();
            return;
        };
        let locale = current_locale(cx);
        let cfg_locale = locale_to_config_locale(locale);

        let read = TokioBridge::read(cx, move || async move {
            let session = facade.get_study_report(report_id).await?;
            let assessment = if session.match_length > 0 {
                Some(facade.get_match_assessment(report_id, cfg_locale).await)
            } else {
                None
            };
            Ok::<_, neondojo::domain_error::DomainError>((session, assessment))
        });

        self.open_report_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.reports.read(cx).open_report_id != Some(report_id) {
                    return;
                }
                ws.reports.as_mut(cx).open_loading = false;
                match res {
                    Ok((session, assessment)) => {
                        ws.reports.as_mut(cx).detail_tab = if session.match_length > 0 {
                            ReportDetailTab::Assessment
                        } else {
                            ReportDetailTab::Decisions
                        };
                        {
                            let mut reports = ws.reports.as_mut(cx);
                            reports.open_session = Some(session);
                            match assessment {
                                Some(Ok(state)) => reports.set_assessments(state),
                                Some(Err(error)) => {
                                    reports.assessment_error =
                                        Some(crate::i18n::format_domain_error(locale, &error))
                                }
                                None => {}
                            }
                        }
                    }
                    Err(err) => {
                        ws.reports.as_mut(cx).open_error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn assessment_updated(&mut self, update: AssessmentUpdate, cx: &mut Context<Self>) {
        let changed = match update {
            AssessmentUpdate::SettingsChanged => None,
            AssessmentUpdate::JobChanged(id) => Some(id),
            AssessmentUpdate::Saved(id) => {
                // Update the loaded row even after leaving the report, without
                // losing the archive's cursor or scroll position.
                self.reports.as_mut(cx).mark_assessed(id);
                cx.notify();
                Some(id)
            }
        };
        if self
            .reports
            .read(cx)
            .open_report_id
            .is_some_and(|id| changed.is_none_or(|other| other == id))
        {
            if self.visible {
                self.load_assessment_for_open_report(cx);
            } else {
                self.assessment_dirty_while_hidden = true;
            }
        }
    }

    pub(super) fn load_assessment_for_open_report(&mut self, cx: &mut Context<Self>) {
        // A notification can arrive before the write returns. Replacing its
        // task would discard the submission response, including conflicts.
        if self.reports.read(cx).assessment_loading {
            self.reports.as_mut(cx).assessment_refresh_pending = true;
            return;
        }
        let Some(report_id) = self.reports.read(cx).open_report_id else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        {
            let mut reports = self.reports.as_mut(cx);
            reports.assessment_loading = true;
            reports.assessment_error = None;
        }
        self.assessment_gen = self.assessment_gen.wrapping_add(1);
        let seq = self.assessment_gen;
        let locale = current_locale(cx);
        let cfg_locale = locale_to_config_locale(locale);

        let read = TokioBridge::read(cx, move || async move {
            facade.get_match_assessment(report_id, cfg_locale).await
        });
        self.assessment_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                ws.finish_assessment_request(report_id, seq, res, cx)
            });
        }));
    }

    fn finish_assessment_request(
        &mut self,
        report_id: Uuid,
        seq: u64,
        result: Result<neondojo::match_assessment::AssessmentState, String>,
        cx: &mut Context<Self>,
    ) {
        if self.assessment_gen != seq || self.reports.read(cx).open_report_id != Some(report_id) {
            return;
        }
        let refresh = {
            let mut reports = self.reports.as_mut(cx);
            reports.assessment_loading = false;
            std::mem::take(&mut reports.assessment_refresh_pending)
        };
        if refresh {
            self.load_assessment_for_open_report(cx);
        }
        match result {
            Ok(state) => self.reports.as_mut(cx).set_assessments(state),
            Err(err) => self.reports.as_mut(cx).assessment_error = Some(err),
        }
        cx.notify();
    }

    pub(super) fn start_assessment_for_open_report(
        &mut self,
        prompt_id: Uuid,
        cx: &mut Context<Self>,
    ) {
        self.change_assessment(AssessmentChange::Start, prompt_id, cx);
    }

    pub(super) fn cancel_assessment_for_open_report(
        &mut self,
        prompt_id: Uuid,
        cx: &mut Context<Self>,
    ) {
        self.change_assessment(AssessmentChange::Cancel, prompt_id, cx);
    }

    fn change_assessment(
        &mut self,
        change: AssessmentChange,
        prompt_id: Uuid,
        cx: &mut Context<Self>,
    ) {
        if self.reports.read(cx).assessment_loading {
            return;
        }
        let (Some(report_id), Some(version)) = (
            self.reports.read(cx).open_report_id,
            self.reports
                .read(cx)
                .open_session
                .as_ref()
                .map(|session| session.study_report_version.unwrap_or(session.version)),
        ) else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let locale = current_locale(cx);
        let cfg_locale = locale_to_config_locale(locale);
        self.reports.as_mut(cx).select_assessment(prompt_id);
        self.report_find_current = 0;
        self.reports.as_mut(cx).assessment_loading = true;
        self.reports.as_mut(cx).assessment_error = None;
        self.assessment_gen = self.assessment_gen.wrapping_add(1);
        let seq = self.assessment_gen;
        cx.notify();

        let task = TokioBridge::write(cx, move || async move {
            match change {
                AssessmentChange::Start => {
                    facade.start_match_assessment(report_id, cfg_locale, version, prompt_id)
                }
                AssessmentChange::Cancel => {
                    facade.cancel_match_assessment(report_id, cfg_locale, version, prompt_id)
                }
            }
            .await
        });
        self.assessment_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |ws, cx| {
                ws.finish_assessment_request(report_id, seq, res, cx)
            });
        }));
    }

    pub(super) fn ensure_report_history_positions(&mut self, cx: &mut Context<Self>) {
        if !self.reports.read(cx).positions.is_empty() || self.reports.read(cx).positions_loading {
            return;
        }
        let (Some(report_id), Some(version)) = (
            self.reports.read(cx).open_report_id,
            self.reports
                .read(cx)
                .open_session
                .as_ref()
                .map(|session| session.study_report_version.unwrap_or(session.version)),
        ) else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.reports.as_mut(cx).positions_loading = true;
        let locale = current_locale(cx);

        let read = TokioBridge::read(cx, move || async move {
            facade.study_report_history(report_id, version).await
        });
        cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.reports.read(cx).open_report_id != Some(report_id) {
                    return;
                }
                ws.reports.as_mut(cx).positions_loading = false;
                match res {
                    Ok(history) => {
                        if let Some(review) = ws
                            .reports
                            .read(cx)
                            .open_session
                            .as_ref()
                            .and_then(|s| s.review.as_ref())
                        {
                            ws.reports.as_mut(cx).positions =
                                build_learning_review_positions(review, &history);
                            ws.reports
                                .update(cx, |state, cx| state.sync_preview_board(cx));
                        }
                    }
                    Err(err) => ws.reports.as_mut(cx).positions_error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
