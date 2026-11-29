use super::super::{
    candidate_data::candidate_notation,
    state::{ActionCb, run_facade},
};
use super::{facade, field, label, read_result, results, show_dialog};
use crate::{
    app_context::DesktopAppContext,
    i18n::current_locale,
    theme::{NeonTheme, NeonTypographyExt},
    tokio_bridge::TokioBridge,
    ui::action_button::ActionButton,
};
use futures_util::StreamExt;
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Task, Window,
    base::StyledExt,
    component::input::{Input, InputState},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::{
    model::{Job, Position},
    position_rollouts::{CreateRolloutRequest, RolloutChoice, RolloutSubject, RolloutTargetQuery},
};
use neondojo_board::{BoardPosition, BoardView, project_move};
use neondojo_i18n::{I18n, Locale, Param, format_datetime_short_local, format_percent};
use std::{collections::HashMap, time::Duration};
use uuid::Uuid;

pub(super) fn open(
    pos: Option<Position>,
    move_id: Option<Uuid>,
    ranked: Vec<String>,
    preview: Option<ActionCb<String>>,
    window: &mut Window,
    cx: &mut App,
) {
    let locale = current_locale(cx);
    let (title, settings) = if move_id.is_some() {
        ("cube", RolloutSubject::Cube.settings())
    } else {
        ("checker", RolloutSubject::Checker.settings())
    };
    let view = cx.new(|cx| {
        let mut input = |v: &str, cx: &mut Context<LocalDialog>| {
            cx.new(|cx| InputState::new(window, cx).default_value(v.to_owned()))
        };
        let mut state = LocalDialog {
            pos,
            move_id,
            ranked,
            preview,
            choices: Vec::new(),
            jobs: Vec::new(),
            selected_job: None,
            selected: [None, None],
            boards: [None, None],
            picker: None,
            loaded: false,
            busy: false,
            error: None,
            load_task: None,
            watchers: HashMap::new(),
            trials: input(&settings.default_trials.to_string(), cx),
            truncation: input(&settings.truncation_plies.unwrap_or(5).to_string(), cx),
            seed: input("1", cx),
            full_game: settings.truncation_plies.is_none(),
        };
        state.load(cx);
        state
    });
    show_dialog(
        view,
        label(locale, title),
        label(locale, "neongammon").to_owned(),
        window,
        cx,
    );
}

struct LocalDialog {
    pos: Option<Position>,
    move_id: Option<Uuid>,
    ranked: Vec<String>,
    preview: Option<ActionCb<String>>,
    choices: Vec<RolloutChoice>,
    jobs: Vec<Job>,
    selected_job: Option<Uuid>,
    selected: [Option<usize>; 2],
    boards: [Option<Entity<BoardView>>; 2],
    picker: Option<usize>,
    loaded: bool,
    busy: bool,
    error: Option<String>,
    load_task: Option<Task<()>>,
    watchers: HashMap<Uuid, Task<()>>,
    trials: Entity<InputState>,
    truncation: Entity<InputState>,
    seed: Entity<InputState>,
    full_game: bool,
}

/// Compare canonical end boards so compact notation, alternate routes and hits resolve to one choice.
fn defaults(pos: &Position, ranked: &[String], choices: &[RolloutChoice]) -> [Option<usize>; 2] {
    let pick = |s: &str| {
        let board = pos.board.as_slice().try_into().ok()?;
        let dice: Vec<_> = pos
            .dice
            .iter()
            .map(|v| u8::try_from(*v))
            .collect::<Result<_, _>>()
            .ok()?;
        let projected = project_move(board, u8::try_from(pos.player).ok()?, &dice, s);
        let after = projected.after_board()?;
        choices.iter().position(|c| c.board.as_slice() == after)
    };
    let played = choices.iter().position(|choice| choice.played);
    [
        played,
        ranked
            .iter()
            .filter_map(|s| pick(s))
            .find(|i| Some(*i) != played),
    ]
}

impl LocalDialog {
    fn position_id(&self) -> Option<Uuid> {
        if self.move_id.is_none() {
            self.pos.as_ref().map(|p| p.id)
        } else {
            None
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let Some(facade) = facade(cx) else {
            self.error = Some(label(locale, "offline").into());
            return;
        };
        let query = RolloutTargetQuery {
            subject: None,
            position_id: self.position_id(),
            move_id: self.move_id,
        };
        let task = TokioBridge::spawn_read(
            cx,
            run_facade(move || async move { facade.rollout_target(query).await }),
        );
        self.watchers.clear();
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                match read_result(result, current_locale(cx)) {
                    Err(e) => {
                        s.error = Some(e);
                        s.loaded = false;
                        s.jobs.clear();
                    }
                    Ok(view) => {
                        if !s.loaded {
                            s.choices = view.choices;
                            if s.move_id.is_none()
                                && let Some(p) = s.pos.as_ref()
                            {
                                s.selected = defaults(p, &s.ranked, &s.choices);
                                s.sync_boards(cx);
                            }
                        }
                        s.loaded = true;
                        s.jobs = view.jobs;
                        if s.selected_job
                            .is_none_or(|id| !s.jobs.iter().any(|j| j.id == id))
                        {
                            s.selected_job = s.jobs.first().map(|j| j.id);
                        }
                        for id in s
                            .jobs
                            .iter()
                            .filter(|job| active(job))
                            .map(|job| job.id)
                            .collect::<Vec<_>>()
                        {
                            s.watch(id, cx);
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    fn watch(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = facade(cx) else {
            return;
        };
        let (tx, mut rx) = tokio::sync::mpsc::channel::<Job>(1);
        let read = TokioBridge::spawn_read(cx, async move {
            let source = facade.clone();
            let events =
                run_facade(move || async move { source.watch_job_events(id, 0).await }).await?;
            futures_util::pin_mut!(events);
            while events.next().await.is_some() {
                let source = facade.clone();
                let snapshot = run_facade(move || async move { source.get_job(id).await }).await?;
                let terminal = !active(&snapshot);
                if tx.send(snapshot).await.is_err() || terminal {
                    break;
                }
            }
            Ok::<_, neondojo::domain_error::DomainError>(())
        });
        let watcher = cx.spawn(async move |this, cx| {
            while let Some(snapshot) = rx.recv().await {
                if this
                    .update(cx, |s, cx| {
                        if let Some(current) = s.jobs.iter_mut().find(|job| job.id == id)
                            && snapshot.updated_at >= current.updated_at
                        {
                            *current = snapshot;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
            let result = read.await;
            let _ = this.update(cx, |s, cx| {
                // A stream can close before its terminal snapshot (e.g. after reconnect).
                if s.jobs.iter().any(|job| job.id == id && active(job)) {
                    if let Err(err) = read_result(result, current_locale(cx)) {
                        s.error = Some(err);
                    }
                    s.load_task = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                        let _ = this.update(cx, |s, cx| s.load(cx));
                    }));
                }
                cx.notify();
            });
        });
        self.watchers.insert(id, watcher);
    }

    fn sync_boards(&mut self, cx: &mut Context<Self>) {
        let Some(pos) = self.pos.as_ref() else {
            return;
        };
        let Some(settings) = cx.try_global::<DesktopAppContext>() else {
            return;
        };
        let atlas = settings.board_atlas.clone();
        let cfg = settings.board_config.clone();
        for (i, selected) in self.selected.iter().enumerate() {
            self.boards[i] = selected.and_then(|index| {
                let choice = self.choices.get(index)?;
                let bp = BoardPosition {
                    board: choice.board.as_slice().try_into().ok()?,
                    player: u8::try_from(pos.player).ok()?,
                    dice: Vec::new(),
                    gnubg_match_id: pos.gnubg_match_id.clone(),
                    notation: String::new(),
                };
                Some(cx.new(|cx| {
                    let mut board = BoardView::new(("rollout-board", i), atlas.clone());
                    board.set_theme_config(cfg.clone(), cx);
                    board.set_show_player_bars(false, cx);
                    board.set_position(bp, cx);
                    board
                }))
            });
        }
    }

    fn request(&self, cx: &App) -> Option<CreateRolloutRequest> {
        let trials: i32 = self.trials.read(cx).value().trim().parse().ok()?;
        let seed = self.seed.read(cx).value().trim().parse().ok()?;
        let truncation_plies = if self.full_game {
            None
        } else {
            let limit = self
                .truncation
                .read(cx)
                .value()
                .trim()
                .parse::<i32>()
                .ok()?;
            (1..=24).contains(&limit).then_some(())?;
            Some(limit)
        };
        let (subject, boards) = if self.move_id.is_some() {
            (RolloutSubject::Cube, Vec::new())
        } else {
            let [Some(a), Some(b)] = self.selected else {
                return None;
            };
            (a != b).then_some(())?;
            (
                RolloutSubject::Checker,
                vec![
                    self.choices.get(a)?.board.clone(),
                    self.choices.get(b)?.board.clone(),
                ],
            )
        };
        (36..=subject.settings().max_trials)
            .contains(&trials)
            .then_some(())?;
        Some(CreateRolloutRequest {
            position_id: self.position_id(),
            move_id: self.move_id,
            subject,
            boards,
            trials,
            truncation_plies,
            seed,
        })
    }

    fn mutate(&mut self, cancel: Option<Uuid>, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let locale = current_locale(cx);
        let Some(facade) = facade(cx) else {
            self.error = Some(label(locale, "offline").into());
            cx.notify();
            return;
        };
        let request = self.request(cx);
        if cancel.is_none() && request.is_none() {
            let subject = if self.move_id.is_some() {
                RolloutSubject::Cube
            } else {
                RolloutSubject::Checker
            };
            self.error = Some(I18n::format(
                locale,
                "rollouts",
                "invalid",
                &[("max", Param::Int(i64::from(subject.settings().max_trials)))],
            ));
            cx.notify();
            return;
        }
        self.load_task = None;
        self.watchers.clear();
        self.busy = true;
        self.error = None;
        let task = TokioBridge::spawn_write(
            cx,
            run_facade(move || async move {
                match cancel {
                    Some(id) => facade.cancel_job(id).await,
                    None => {
                        facade
                            .create_rollout(request.expect("validated rollout"))
                            .await
                    }
                }
            }),
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                match read_result(result, current_locale(cx)) {
                    Ok(job) => s.selected_job = Some(job.id),
                    Err(e) => s.error = Some(e),
                }
                s.load(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn choices_view(&self, locale: Locale, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut pane = div().v_flex().gap(px(6.));
        if self.choices.len() < 2 {
            return pane.child(label(locale, "forced"));
        }
        let mut pair = div().h_flex().gap(px(8.));
        for i in 0..2 {
            let caption = self.selected[i]
                .and_then(|idx| self.choices.get(idx))
                .map(|c| self.move_text(locale, &c.notation))
                .unwrap_or_else(|| label(locale, "choose").into());
            let mut cell = div().v_flex().flex_1().min_w_0().child(
                ActionButton::new(("rollout-choice", i))
                    .tab_stop()
                    .label(format!("{} · {caption}", if i == 0 { "A" } else { "B" }))
                    .active(self.picker == Some(i))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.picker = (s.picker != Some(i)).then_some(i);
                        cx.notify();
                    })),
            );
            if let Some(b) = &self.boards[i] {
                cell = cell.child(div().h(px(143.)).w_full().child(b.clone()));
            }
            pair = pair.child(cell);
        }
        pane = pane.child(pair);
        if let Some(i) = self.picker {
            pane = pane.child(
                div()
                    .id("rollout-legal-moves")
                    .max_h(px(158.))
                    .overflow_y_scroll()
                    .child(div().h_flex().flex_wrap().gap(px(4.)).children(
                        self.choices.iter().enumerate().map(|(idx, c)| {
                            ActionButton::new(("rollout-legal", idx))
                                .label(self.move_text(locale, &c.notation))
                                .tab_stop()
                                .active(self.selected[i] == Some(idx))
                                .disabled(self.selected[1 - i] == Some(idx))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.selected[i] = Some(idx);
                                    s.picker = None;
                                    s.sync_boards(cx);
                                    cx.notify();
                                }))
                        }),
                    )),
            );
        }
        pane
    }

    fn move_text(&self, locale: Locale, notation: &str) -> String {
        self.pos.as_ref().map_or_else(
            || notation.to_owned(),
            |p| candidate_notation(locale, p, notation),
        )
    }
}

fn active(j: &Job) -> bool {
    matches!(j.status.as_str(), "queued" | "running")
}

impl Render for LocalDialog {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let mut body = div()
            .id("local-rollout")
            .max_h(w.viewport_size().height * 0.7)
            .overflow_y_scroll()
            .v_flex()
            .gap(px(8.))
            .text_table();
        if let Some(err) = &self.error {
            body = body
                .child(div().text_color(p.danger_text).child(err.clone()))
                .child(
                    ActionButton::new("rollout-retry")
                        .tab_stop()
                        .label(label(locale, "refresh"))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.error = None;
                            s.load(cx);
                            cx.notify();
                        })),
                );
        }
        if !self.loaded {
            return body.when(self.error.is_none(), |el| {
                el.child(label(locale, "loading"))
            });
        }
        if self.move_id.is_none() {
            body = body.child(self.choices_view(locale, cx));
        }
        let input = |key: &'static str, state: &Entity<InputState>| {
            div()
                .v_flex()
                .w(px(152.))
                .child(label(locale, key))
                .child(Input::new(state).id(key))
        };
        body = body
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_end()
                    .gap(px(7.))
                    .child(input("trials", &self.trials))
                    .child(input("seed", &self.seed))
                    .when(!self.full_game, |el| {
                        el.child(input("halfMoves", &self.truncation))
                    })
                    .child(
                        ActionButton::new("rollout-full")
                            .label(label(locale, "full"))
                            .active(self.full_game)
                            .tab_stop()
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.full_game = !s.full_game;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                ActionButton::new("rollout-start")
                    .label(label(locale, "start"))
                    .tab_stop()
                    .disabled(
                        self.busy
                            || (self.move_id.is_none()
                                && (self.selected[0].is_none() || self.selected[1].is_none())),
                    )
                    .on_click(cx.listener(|s, _, _, cx| s.mutate(None, cx))),
            );
        if !self.jobs.is_empty() {
            body = body
                .child(div().text_label().child(label(locale, "saved")))
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap(px(4.))
                        .children(self.jobs.iter().map(|j| {
                            let id = j.id;
                            let status = if j.error.as_deref() == Some("Cancelled by user") {
                                "cancelled"
                            } else {
                                j.status.as_str()
                            };
                            ActionButton::new(SharedString::from(format!("rollout-job-{id}")))
                                .tab_stop()
                                .active(self.selected_job == Some(id))
                                .label(format!(
                                    "{} · {} · {}",
                                    format_datetime_short_local(locale, j.created_at),
                                    neondojo_i18n::I18n::t(locale, "rollouts", status),
                                    format_percent(locale, f64::from(j.progress) / 100., 0)
                                ))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.selected_job = Some(id);
                                    cx.notify();
                                }))
                        })),
                );
        }
        if let Some(j) = self.jobs.iter().find(|j| Some(j.id) == self.selected_job) {
            let id = j.id;
            if active(j) {
                body = body.child(
                    ActionButton::new("rollout-cancel")
                        .label(label(locale, "cancel"))
                        .disabled(self.busy)
                        .tab_stop()
                        .on_click(cx.listener(move |s, _, _, cx| s.mutate(Some(id), cx))),
                );
            }
            if let Some(err) = j
                .error
                .as_ref()
                .filter(|e| e.as_str() != "Cancelled by user")
            {
                body = body.child(div().text_color(p.danger_text).child(err.clone()));
            }
            if let Some(engine) = j
                .engine_snapshot
                .as_ref()
                .and_then(|s| s.open_sage.as_ref())
            {
                body = body.child(format!(
                    "NeonGammon {} · {} · {}",
                    engine.package_version,
                    field(locale, "threads", engine.threads),
                    field(locale, "model", &engine.artifact_fingerprint)
                ));
            }
            if let Some(v) = &j.result {
                match serde_json::from_value(v.clone()) {
                    Ok(result) => {
                        let preview = self.preview.clone();
                        body =
                            body.child(results::local(locale, &result, self.pos.as_ref(), preview));
                    }
                    Err(_) => body = body.child(label(locale, "unreadable")),
                }
            }
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::analysis::tests::sample_position;

    #[test]
    fn default_comparison_preserves_played_and_skips_equivalent_paths() {
        let pos = sample_position(Uuid::new_v4(), 1, 1);
        let choice = |notation: &str, played| RolloutChoice {
            notation: notation.to_owned(),
            board: project_move(
                pos.board.as_slice().try_into().unwrap(),
                0,
                &[3, 1],
                notation,
            )
            .after_board()
            .unwrap()
            .to_vec(),
            played,
        };
        let choices = [choice("24/21 24/23", false), choice("8/5 6/5", true)];
        let ranked = ["6/5 8/5".to_owned(), "24/23 24/21".to_owned()];
        assert_eq!(defaults(&pos, &ranked, &choices), [Some(1), Some(0)]);
        assert_eq!(defaults(&pos, &ranked[..1], &choices), [Some(1), None]);
        assert_eq!(defaults(&pos, &[], &choices), [Some(1), None]);
    }
}
