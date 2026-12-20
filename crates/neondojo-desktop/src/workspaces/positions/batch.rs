//! Serial position analysis. Reuse an existing job without claiming cancellation rights.
use super::*;
use crate::{
    app_context::DesktopAppContext,
    i18n::format_domain_error,
    ui::{
        engine_choices::{
            EnginePurpose, analysis_engine, depth_radios, engine_id, engine_radios,
            supported_depth_or_first,
        },
        modal::{ModalBusyLock, ModalConfig, ModalSize, open_modal_dialog},
    },
};
use neondojo::{
    api::{JobRequest, MatchAnalysisEngine, PositionJobKind},
    facade::BackendFacade,
    settings::EngineInfo,
};
use neondojo_i18n::format_ply;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::watch;
use uuid::Uuid;

#[derive(Clone, Copy, Default)]
struct Progress {
    finished: usize,
    percent: i32,
}

struct Batch {
    owner: Entity<PositionsWorkspace>,
    facade: BackendFacade,
    ids: Vec<Uuid>,
    options: Option<(Vec<EngineInfo>, MatchAnalysisEngine, i32)>,
    busy: ModalBusyLock,
    cancelled: Arc<AtomicBool>,
    progress: Progress,
    result: Option<String>,
}

pub(super) fn open(
    ids: Vec<Uuid>,
    owner: Entity<PositionsWorkspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(facade) = cx
        .try_global::<DesktopAppContext>()
        .and_then(|c| c.facade())
    else {
        return;
    };
    let busy = ModalBusyLock::new_entity(false, cx);
    let locale = current_locale(cx);
    let dialog = cx.new(|cx| {
        let f = facade.clone();
        let task = TokioBridge::read(cx, move || async move {
            tokio::try_join!(f.get_configuration(), f.list_engines())
        });
        cx.spawn(async move |this, cx| {
            let data = task.await;
            let _ = this.update(cx, |v: &mut Batch, cx| {
                match data {
                    Ok(Ok((config, engines))) => {
                        let defaults = config.current_configuration.analysis;
                        v.options =
                            Some((engines, analysis_engine(&defaults.engine), defaults.plies));
                    }
                    Ok(Err(err)) => v.result = Some(format_domain_error(locale, &err)),
                    Err(_) => {
                        v.result = Some(I18n::t(locale, "app", "error.invalidResponse").to_owned())
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Batch {
            owner,
            facade,
            ids,
            options: None,
            busy: busy.clone(),
            cancelled: Arc::default(),
            progress: Progress::default(),
            result: None,
        }
    });
    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(I18n::t(locale, "position-browser", "analyzeSelection"))
            .size(ModalSize::Wide)
            .busy_lock(busy),
        move |_, _| dialog.clone().into_any_element(),
        None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        None,
    );
}

impl Batch {
    fn start(&mut self, cx: &mut Context<Self>) {
        let Some((_, engine, plies)) = self.options.as_ref() else {
            return;
        };
        if self.busy.is_busy_cx(cx) || self.result.is_some() {
            return;
        }
        let (engine, plies) = (*engine, *plies);
        let facade = self.facade.clone();
        let ids = self.ids.clone();
        let stop = self.cancelled.clone();
        let (tx, mut rx) = watch::channel(Progress::default());
        let locale = current_locale(cx);
        self.busy.set_busy_cx(true, cx);
        let task = TokioBridge::write(cx, move || async move {
            for (index, position_id) in ids.into_iter().enumerate() {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let request = JobRequest {
                    position_id,
                    engine_id: Some(engine),
                    plies: Some(plies),
                    kind: PositionJobKind::Analysis,
                };
                let (mut job, created) = facade
                    .submit_batch_position(request)
                    .await
                    .map_err(|e| format_domain_error(locale, &e))?;
                while matches!(job.status.as_str(), "queued" | "running") {
                    if stop.load(Ordering::Acquire) {
                        if created {
                            facade
                                .cancel_job(job.id)
                                .await
                                .map_err(|e| format_domain_error(locale, &e))?;
                        }
                        return Ok(());
                    }
                    tx.send_replace(Progress {
                        finished: index,
                        percent: job.progress,
                    });
                    tokio::time::sleep(std::time::Duration::from_millis(350)).await;
                    job = facade
                        .get_job(job.id)
                        .await
                        .map_err(|e| format_domain_error(locale, &e))?;
                }
                if job.status != "completed" {
                    return Err(job
                        .error
                        .map(|error| crate::i18n::format_job_error_text(locale, &error))
                        .unwrap_or(job.status));
                }
                tx.send_replace(Progress {
                    finished: index + 1,
                    percent: 0,
                });
            }
            Ok(())
        });
        cx.spawn(async move |this, cx| {
            while rx.changed().await.is_ok() {
                let progress = *rx.borrow_and_update();
                let _ = this.update(cx, |v, cx| {
                    v.progress = progress;
                    cx.notify();
                });
            }
            let result = task.await;
            let _ = this.update(cx, |v, cx| {
                v.busy.set_busy_cx(false, cx);
                v.result = Some(match result {
                    Ok(Ok(())) => I18n::t(
                        locale,
                        "position-browser",
                        if v.progress.finished == v.ids.len() {
                            "batchDone"
                        } else {
                            "batchStopped"
                        },
                    )
                    .to_owned(),
                    Ok(Err(message)) => message,
                    Err(_) => I18n::t(locale, "app", "error.invalidResponse").to_owned(),
                });
                v.owner.update(cx, |ws, cx| ws.mark_dirty_or_refresh(cx));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for Batch {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let pb = |key| I18n::t(locale, "position-browser", key);
        let p = NeonTheme::current_palette(cx);
        let mut panel = div().v_flex().gap(px(10.)).text_color(p.text);
        if self.ids.is_empty() {
            return panel.child(pb("batchEmpty"));
        }
        panel = panel.child(format!(
            "{} / {}  {}",
            self.progress.finished,
            self.ids.len(),
            pb("batchEligible")
        ));
        if let Some(result) = &self.result {
            return panel.child(result.clone());
        }
        let Some((engines, engine, plies)) = &self.options else {
            return panel.child(pb("loading"));
        };
        let owner = cx.entity();
        if self.busy.is_busy_cx(cx) {
            return panel
                .child(format!(
                    "{} · {} · {}%",
                    crate::review::engine_display_name(engine_id(*engine)),
                    format_ply(locale, *plies as u32),
                    self.progress.percent
                ))
                .child(
                    ActionButton::new("batch-cancel")
                        .palette(p)
                        .label(pb("batchCancel"))
                        .disabled(self.cancelled.load(Ordering::Acquire))
                        .on_click(move |_, _, cx| {
                            owner.update(cx, |v, cx| {
                                v.cancelled.store(true, Ordering::Release);
                                cx.notify();
                            })
                        }),
                );
        }
        let purpose = EnginePurpose::Analysis;
        let depths = purpose.supported_depths(engines, *engine);
        let enabled = purpose.engine_available(engines, *engine) && depths.contains(plies);
        let engine_owner = owner.clone();
        let depth_owner = owner.clone();
        panel
            .child(engine_radios(
                "batch-engine",
                purpose,
                engines,
                *engine,
                locale,
                move |next, _, cx| {
                    engine_owner.update(cx, |v, cx| {
                        if let Some((engines, engine, depth)) = &mut v.options {
                            *engine = *next;
                            if let Some(d) = supported_depth_or_first(
                                &purpose.supported_depths(engines, *next),
                                *depth,
                            ) {
                                *depth = d;
                            }
                            cx.notify();
                        }
                    });
                },
            ))
            .child(depth_radios(
                "batch-depth",
                locale,
                depths,
                *plies,
                move |next, _, cx| {
                    depth_owner.update(cx, |v, cx| {
                        if let Some((_, _, depth)) = &mut v.options {
                            *depth = *next;
                            cx.notify();
                        }
                    });
                },
            ))
            .child(
                ActionButton::new("batch-start")
                    .primary()
                    .label(pb("batchStart"))
                    .palette(p)
                    .disabled(!enabled)
                    .on_click(move |_, _, cx| owner.update(cx, |v, cx| v.start(cx))),
            )
    }
}
