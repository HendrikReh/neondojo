use super::super::{
    candidate_data::candidate_notation, jobs::apply_job_event_progress, state::ActionCb,
};
use super::{facade, field, label, read_result, results, show_dialog_with_busy};
use crate::{
    app_context::DesktopAppContext,
    i18n::current_locale,
    theme::{NeonTheme, NeonTypographyExt},
    tokio_bridge::TokioBridge,
    ui::{
        action_button::ActionButton,
        engine_choices::{
            ROLLOUT_ENGINES, depth_radios, engine_id, rollout_engine_available,
            rollout_engine_radios,
        },
        modal::ModalBusyLock,
        radios_by_id,
        searchable_select::searchable_select,
    },
};
use futures_util::StreamExt;
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Task, TestSupportExt, Window,
    base::StyledExt,
    component::{
        input::{Input, InputState},
        searchable_list::SearchableListItem,
        switch::Switch,
        tooltip::Tooltip,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::{
    api::MatchAnalysisEngine,
    model::{Job, JobEvent, Position},
    position_rollouts::{CreateRolloutRequest, RolloutChoice, RolloutSubject, RolloutTargetQuery},
    settings::{EngineInfo, EngineSnapshot},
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
    let busy_lock = ModalBusyLock::new_entity(false, cx);
    let dialog_lock = busy_lock.clone();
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
            loaded: false,
            busy: false,
            busy_lock: dialog_lock,
            error: None,
            validation_error: None,
            load_task: None,
            watchers: HashMap::new(),
            engine: None,
            engines: Vec::new(),
            cubeful: false,
            decision_plies: settings.decision_plies,
            trials: input(&settings.default_trials.to_string(), cx),
            truncation: input(&settings.truncation_plies.unwrap_or(5).to_string(), cx),
            seed: input("1", cx),
            full_game: settings.truncation_plies.is_none(),
        };
        state.load(cx);
        state.load_engines(cx);
        state
    });
    show_dialog_with_busy(
        view,
        label(locale, title),
        label(locale, "local").to_owned(),
        busy_lock,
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
    loaded: bool,
    busy: bool,
    busy_lock: ModalBusyLock,
    error: Option<String>,
    validation_error: Option<String>,
    load_task: Option<Task<()>>,
    watchers: HashMap<Uuid, Task<()>>,
    /// NeonGammon, TachiAI or PureTD: the user's pick, else the engine a
    /// rollout starts on. `None` while the installed engines are being read.
    engine: Option<MatchAnalysisEngine>,
    engines: Vec<EngineInfo>,
    /// TachiAI checker plays with the cube, which BGBlitz rolls out without
    /// variance reduction.
    cubeful: bool,
    decision_plies: i32,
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

#[derive(Clone, Hash)]
struct MoveOption {
    index: usize,
    notation: SharedString,
    disabled: bool,
}

impl SearchableListItem for MoveOption {
    type Value = usize;

    fn title(&self) -> SharedString {
        self.notation.clone()
    }

    fn value(&self) -> &usize {
        &self.index
    }

    fn disabled(&self) -> bool {
        self.disabled
    }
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
        let task = TokioBridge::read(
            cx,
            move || async move { facade.rollout_target(query).await },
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

    /// Reads which engines are installed and starts on the analysis engine
    /// when it rolls out, else on the first installed one.
    fn load_engines(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = facade(cx) else {
            self.engines_read(Vec::new(), None);
            return;
        };
        let read = TokioBridge::read(cx, move || async move {
            let engines = facade.list_engines().await?;
            let settings = facade.get_settings().await.ok();
            Ok::<_, neondojo::domain_error::DomainError>((engines, settings))
        });
        cx.spawn(async move |this, cx| {
            let (engines, settings) = match read.await {
                Ok(Ok(read)) => read,
                _ => (Vec::new(), None),
            };
            let _ = this.update(cx, |s, cx| {
                s.engines_read(
                    engines,
                    settings.as_ref().map(|s| s.analysis_engine.as_str()),
                );
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes the installed engines and, unless the user has picked an
    /// engine meanwhile, the one a rollout starts on.
    fn engines_read(&mut self, engines: Vec<EngineInfo>, analysis_engine: Option<&str>) {
        let default = default_engine(&engines, analysis_engine);
        self.engines = engines;
        self.engine.get_or_insert(default);
    }

    fn watch(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = facade(cx) else {
            return;
        };
        enum RolloutWatchMsg {
            Snapshot(Box<Job>),
            Progress(JobEvent),
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel::<RolloutWatchMsg>(4);
        let read = TokioBridge::read(cx, move || async move {
            let initial = facade.get_job(id).await?;
            let initial_terminal = !active(&initial);
            if tx
                .send(RolloutWatchMsg::Snapshot(Box::new(initial)))
                .await
                .is_err()
                || initial_terminal
            {
                return Ok::<_, neondojo::domain_error::DomainError>(());
            }
            let events = facade.watch_job_events(id, 0).await?;
            futures_util::pin_mut!(events);
            while let Some(ev) = events.next().await {
                let ev_status = ev.data.get("status").and_then(|v| v.as_str());
                let terminal = matches!(ev.event.as_str(), "completed" | "failed")
                    || matches!(ev_status, Some("completed" | "failed"));
                if terminal {
                    let snapshot = facade.get_job(id).await?;
                    let _ = tx.send(RolloutWatchMsg::Snapshot(Box::new(snapshot))).await;
                    break;
                }
                if tx.send(RolloutWatchMsg::Progress(ev)).await.is_err() {
                    break;
                }
            }
            Ok::<_, neondojo::domain_error::DomainError>(())
        });
        let watcher = cx.spawn(async move |this, cx| {
            let mut last_event_id = 0i64;
            while let Some(msg) = rx.recv().await {
                if this
                    .update(cx, |s, cx| {
                        if let Some(current) = s.jobs.iter_mut().find(|job| job.id == id) {
                            match msg {
                                RolloutWatchMsg::Snapshot(snapshot) => {
                                    if snapshot.updated_at >= current.updated_at {
                                        *current = *snapshot;
                                        cx.notify();
                                    }
                                }
                                RolloutWatchMsg::Progress(ev) => {
                                    if apply_job_event_progress(current, &ev, &mut last_event_id) {
                                        cx.notify();
                                    }
                                }
                            }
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
                    crate::app_context::bind_localized_board_labels(&mut board, cx);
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
        let engine = self.engine?;
        Some(CreateRolloutRequest {
            position_id: self.position_id(),
            move_id: self.move_id,
            subject,
            boards,
            decision_plies: Some(self.decision_plies),
            trials,
            truncation_plies,
            seed,
            engine: Some(engine_id(engine).to_owned()),
            cubeful: (engine == MatchAnalysisEngine::Tachiai && subject == RolloutSubject::Checker)
                .then_some(self.cubeful),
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
            self.validation_error = Some(I18n::format(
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
        self.busy_lock.set_busy_cx(true, cx);
        self.error = None;
        self.validation_error = None;
        let task = TokioBridge::write(cx, move || async move {
            match cancel {
                Some(id) => facade.cancel_job(id).await,
                None => {
                    facade
                        .create_rollout(request.expect("validated rollout"))
                        .await
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                s.busy_lock.set_busy_cx(false, cx);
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

    fn choices_view(
        &self,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        if self.choices.len() < 2 {
            return div().child(label(locale, "forced"));
        }
        let mut pair = div().h_flex().gap(px(8.));
        let choices: Vec<_> = self
            .choices
            .iter()
            .map(|c| SharedString::from(self.move_text(locale, &c.notation)))
            .collect();
        for (i, (slot, id)) in [("A", "rollout-choice-a"), ("B", "rollout-choice-b")]
            .into_iter()
            .enumerate()
        {
            let options = choices
                .iter()
                .enumerate()
                .map(|(index, notation)| MoveOption {
                    index,
                    notation: notation.clone(),
                    disabled: self.selected[1 - i] == Some(index),
                })
                .collect();
            let select = searchable_select(
                id,
                options,
                self.selected[i],
                move |dialog, index, _, cx| {
                    if dialog.selected[1 - i] != Some(index) {
                        dialog.selected[i] = Some(index);
                        dialog.sync_boards(cx);
                    }
                },
                window,
                cx,
            )
            .accessibility_label(format!("{slot} · {}", label(locale, "choose")))
            .placeholder(label(locale, "choose"))
            .search_placeholder(label(locale, "searchMoves"));
            let cell = div()
                .v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(4.))
                        .child(slot)
                        .child(div().flex_1().min_w_0().child(select)),
                )
                .when_some(self.boards[i].as_ref(), |cell, board| {
                    cell.child(
                        div()
                            .h(px(BoardView::MIN_CANVAS_HEIGHT))
                            .w_full()
                            .child(board.clone()),
                    )
                });
            pair = pair.child(cell);
        }
        pair
    }

    fn move_text(&self, locale: Locale, notation: &str) -> String {
        self.pos.as_ref().map_or_else(
            || notation.to_owned(),
            |p| candidate_notation(locale, p, notation),
        )
    }
}

/// The engine a new rollout starts on: the analysis engine when it rolls
/// out and is installed, else the first installed one, else NeonGammon
/// (native).
fn default_engine(engines: &[EngineInfo], analysis_engine: Option<&str>) -> MatchAnalysisEngine {
    let installed = |engine: &MatchAnalysisEngine| rollout_engine_available(engines, *engine);
    let mut options = ROLLOUT_ENGINES.iter().map(|(engine, _)| *engine);
    options
        .clone()
        .find(|engine| Some(engine_id(*engine)) == analysis_engine && installed(engine))
        .or_else(|| options.find(installed))
        .unwrap_or(MatchAnalysisEngine::NeonGammonNative)
}

/// The engine of a saved rollout and its rollout heading.
pub(super) fn job_engine(snapshot: &EngineSnapshot) -> (&'static str, &'static str) {
    match snapshot.engine_id.as_str() {
        "tachiai" => ("TachiAI", "tachiai"),
        "puretd" => ("PureTD", "puretd"),
        _ => ("NeonGammon", "neongammon"),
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
        if let Some(err) = &self.validation_error {
            body = body.child(div().text_color(p.danger_text).child(err.clone()));
        }
        if !self.loaded {
            return body.when(self.error.is_none(), |el| {
                el.child(label(locale, "loading"))
            });
        }
        if self.move_id.is_none() {
            body = body
                .child(crate::ui::modal::dialog_card(p).child(self.choices_view(locale, w, cx)));
        }
        let subject = if self.move_id.is_some() {
            RolloutSubject::Cube
        } else {
            RolloutSubject::Checker
        };
        let max_trials = subject.settings().max_trials;
        let trials_hint = format!("36–{max_trials}");
        let current_trials = self.trials.read(cx).value().trim().parse::<u32>().ok();
        let input = |key: &'static str, state: &Entity<InputState>, hint: Option<String>| {
            div()
                .v_flex()
                .gap(px(4.))
                .w(px(164.))
                .child(
                    div()
                        .h_flex()
                        .items_baseline()
                        .justify_between()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_label()
                                .text_color(p.muted)
                                .truncate()
                                .child(label(locale, key)),
                        )
                        .when_some(hint, |el, h| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .text_micro()
                                    .tabular_nums()
                                    .text_color(p.muted)
                                    .child(h),
                            )
                        }),
                )
                .child(div().mono_font().child(Input::new(state).id(key)))
        };
        let tachiai = self.engine == Some(MatchAnalysisEngine::Tachiai);
        let puretd = self.engine == Some(MatchAnalysisEngine::Puretd);
        let weak = cx.entity().downgrade();
        let can_start = !(self.busy
            || self.engine.is_none()
            || (self.move_id.is_none()
                && (self.selected[0].is_none() || self.selected[1].is_none())));

        let mut trials_presets = div().h_flex().flex_wrap().items_center().gap(px(5.));
        for &n in &[144u32, 324, 648, 1296] {
            if n <= max_trials as u32 {
                trials_presets = trials_presets.child(crate::ui::modal::dialog_preset_chip(
                    SharedString::from(format!("rollout-trials-preset-{n}")),
                    SharedString::from(n.to_string()),
                    current_trials == Some(n),
                    self.busy,
                    p,
                    cx.listener(move |s, _, window, cx| {
                        s.trials
                            .update(cx, |inp, cx| inp.set_value(n.to_string(), window, cx));
                        s.error = None;
                        cx.notify();
                    }),
                ));
            }
        }

        let mut config_card = crate::ui::modal::dialog_card(p).gap(px(10.)).child(
            div()
                .h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .text_label()
                        .text_color(p.muted)
                        .child(label(locale, "engine")),
                )
                .child(rollout_engine_radios(
                    "rollout-engine",
                    &self.engines,
                    self.engine,
                    locale,
                    move |&engine, _, cx| {
                        let _ = weak.update(cx, |s, cx| {
                            s.engine = Some(engine);
                            cx.notify();
                        });
                    },
                ))
                .when(tachiai && subject == RolloutSubject::Checker, |row| {
                    row.child(
                        Switch::new("rollout-cubeful")
                            .flex_none()
                            .label(label(locale, "cubeful"))
                            .checked(self.cubeful)
                            .on_change(cx.listener(|s, &checked, _, cx| {
                                s.cubeful = checked;
                                cx.notify();
                            })),
                    )
                }),
        );
        if self.engine.is_none() {
            config_card = config_card.child(
                div()
                    .id("rollout-engines-reading")
                    .test_support()
                    .text_meta()
                    .text_color(p.muted)
                    .child(label(locale, "enginesReading")),
            );
        }
        if tachiai {
            let hint = if subject == RolloutSubject::Cube {
                "tachiaiCube"
            } else if self.cubeful {
                "tachiaiCubeful"
            } else {
                "tachiaiCubeless"
            };
            config_card = config_card.child(
                div()
                    .text_meta()
                    .text_color(p.muted)
                    .child(label(locale, hint)),
            );
        } else if puretd {
            let hint = if subject == RolloutSubject::Cube {
                "puretdCube"
            } else {
                "puretdChecker"
            };
            config_card = config_card.child(
                div()
                    .text_meta()
                    .text_color(p.muted)
                    .child(label(locale, hint)),
            );
        }
        config_card = config_card
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(12.))
                    .child(
                        div()
                            .v_flex()
                            .gap(px(5.))
                            .child(input("trials", &self.trials, Some(trials_hint)))
                            .child(trials_presets),
                    )
                    .child(input("seed", &self.seed, None))
                    .when(subject == RolloutSubject::Checker, |row| {
                        row.child(
                            div()
                                .v_flex()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_label()
                                        .text_color(p.muted)
                                        .child(label(locale, "simulationDepth")),
                                )
                                .child(div().min_h(px(32.)).h_flex().items_center().child(
                                    depth_radios(
                                        "rollout-depth",
                                        locale,
                                        (1..=subject.settings().decision_plies).collect(),
                                        self.decision_plies,
                                        cx.listener(|s, &depth, _, cx| {
                                            s.decision_plies = depth;
                                            cx.notify();
                                        }),
                                    ),
                                )),
                        )
                    })
                    .when(!self.full_game, |el| {
                        el.child(input(
                            "halfMoves",
                            &self.truncation,
                            Some("1–24".to_owned()),
                        ))
                    })
                    .child(
                        div()
                            .v_flex()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_label()
                                    .text_color(p.muted)
                                    .child(label(locale, "full")),
                            )
                            .child(
                                div().min_h(px(32.)).h_flex().items_center().child(
                                    Switch::new("rollout-full")
                                        .flex_none()
                                        .checked(self.full_game)
                                        .on_change(cx.listener(|s, &checked, _, cx| {
                                            s.full_game = checked;
                                            cx.notify();
                                        })),
                                ),
                            ),
                    ),
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_end()
                    .pt(px(4.))
                    .child(
                        ActionButton::new("rollout-start")
                            .icon(crate::ui::icons::ActionIconName::Play)
                            .label(label(locale, "start"))
                            .primary()
                            .palette(p)
                            .tab_stop()
                            .disabled(!can_start)
                            .on_click(cx.listener(|s, _, _, cx| s.mutate(None, cx))),
                    ),
            );

        body = body.child(config_card);
        if !self.jobs.is_empty() {
            let mut runs_card = crate::ui::modal::dialog_section_card(
                label(locale, "saved"),
                Some(SharedString::from(self.jobs.len().to_string())),
                p,
            )
            .child(radios_by_id(
                "rollout-saved-runs",
                self.jobs.iter().map(|job| {
                    let status = if job.error.as_deref() == Some("Cancelled by user") {
                        "cancelled"
                    } else {
                        job.status.as_str()
                    };
                    let (engine, _) = job_engine(&job.engine_snapshot);
                    let caption = format!(
                        "{engine} · {} · {} · {}",
                        format_datetime_short_local(locale, job.created_at),
                        I18n::t(locale, "rollouts", status),
                        format_percent(locale, f64::from(job.progress) / 100., 0),
                    );
                    (job.id, caption)
                }),
                self.selected_job,
                |dialog, id, _, _| dialog.selected_job = Some(id),
                cx,
            ));
            if let Some(j) = self.jobs.iter().find(|j| Some(j.id) == self.selected_job) {
                let id = j.id;
                if active(j) {
                    runs_card = runs_card.child(
                        div().h_flex().child(
                            ActionButton::new("rollout-cancel")
                                .icon(crate::ui::icons::ActionIconName::Cancel)
                                .label(label(locale, "cancel"))
                                .palette(p)
                                .disabled(self.busy)
                                .tab_stop()
                                .on_click(cx.listener(move |s, _, _, cx| s.mutate(Some(id), cx))),
                        ),
                    );
                }
                if let Some(err) = j
                    .error
                    .as_ref()
                    .filter(|e| e.as_str() != "Cancelled by user")
                {
                    runs_card = runs_card.child(
                        crate::ui::banners::StatusBanner::new(
                            "rollout-job-error",
                            crate::ui::banners::BannerKind::Error,
                            crate::i18n::format_job_error_text(locale, err),
                        )
                        .palette(p),
                    );
                }
                if let Some(engine) = j.engine_snapshot.neongammon.as_ref() {
                    let full_fp = engine.artifact_fingerprint.clone();
                    let short_fp: String = full_fp.chars().take(12).collect();
                    let short_display = if full_fp.chars().count() > 12 {
                        format!("{short_fp}…")
                    } else {
                        short_fp
                    };
                    runs_card = runs_card.child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .text_meta()
                            .text_color(p.muted)
                            .child(format!(
                                "NeonGammon {} · {}",
                                engine.package_version,
                                field(locale, "threads", engine.threads),
                            ))
                            .child(
                                div()
                                    .id("rollout-model-fingerprint")
                                    .tab_index(0)
                                    .mono_font()
                                    .tooltip(move |w, cx| {
                                        Tooltip::new(full_fp.clone()).build(w, cx)
                                    })
                                    .child(field(locale, "model", short_display)),
                            ),
                    );
                }
                if let Some(engine) = j.engine_snapshot.tachiai.as_ref() {
                    let full_fp = engine.weights_fingerprint.clone();
                    let short_fp: String = full_fp.chars().take(12).collect();
                    runs_card = runs_card.child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .text_meta()
                            .text_color(p.muted)
                            .child(format!(
                                "{} · {}",
                                engine.name(),
                                field(locale, "threads", engine.threads),
                            ))
                            .child(
                                div()
                                    .id("rollout-weights-fingerprint")
                                    .tab_index(0)
                                    .mono_font()
                                    .tooltip(move |w, cx| {
                                        Tooltip::new(full_fp.clone()).build(w, cx)
                                    })
                                    .child(field(locale, "weights", format!("{short_fp}…"))),
                            ),
                    );
                }
                if let Some(engine) = j.engine_snapshot.puretd.as_ref() {
                    let full_fp = engine.weights_fingerprint.clone();
                    let short_fp: String = full_fp.chars().take(12).collect();
                    runs_card = runs_card.child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .text_meta()
                            .text_color(p.muted)
                            .child(format!(
                                "{} · {}",
                                engine.name(),
                                field(locale, "threads", engine.threads),
                            ))
                            .child(
                                div()
                                    .id("rollout-puretd-weights-fingerprint")
                                    .tab_index(0)
                                    .mono_font()
                                    .tooltip(move |w, cx| {
                                        Tooltip::new(full_fp.clone()).build(w, cx)
                                    })
                                    .child(field(locale, "weights", format!("{short_fp}…"))),
                            ),
                    );
                }
                if let Some(v) = &j.result {
                    match serde_json::from_value(v.clone()) {
                        Ok(result) => {
                            let preview = self.preview.clone();
                            runs_card = runs_card.child(results::local(
                                locale,
                                job_engine(&j.engine_snapshot).1,
                                &result,
                                self.pos.as_ref(),
                                preview,
                                p,
                                cx,
                            ));
                        }
                        Err(_) => runs_card = runs_card.child(label(locale, "unreadable")),
                    }
                }
            }
            body = body.child(runs_card);
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::analysis::tests::{sample_job, sample_position};
    use gpui_kit::{TestAppContext, WindowOptions, test::TestWindowExt};

    #[gpui_kit::test]
    fn local_rollout_controls_follow_subject_and_retain_truncation(cx: &mut TestAppContext) {
        let _loaded = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            // Supply a loaded, empty rollout history without querying a library.
            cx.observe_new(|dialog: &mut LocalDialog, _, cx| {
                dialog.loaded = true;
                dialog.error = None;
                cx.notify();
            })
        });
        for subject in [RolloutSubject::Checker, RolloutSubject::Cube] {
            let (window, _) = cx.update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    cx.new(|_| gpui_kit::Empty)
                })
                .unwrap()
            });
            let checker = subject == RolloutSubject::Checker;
            cx.update_window(window, |_, window, cx| {
                let move_id = (!checker).then(Uuid::new_v4);
                open(None, move_id, vec![], None, window, cx);
            })
            .unwrap();
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                assert_eq!(window.find("rollout-full").checked(), Some(checker));
                if checker {
                    let group = "rollout-depth";
                    assert_eq!(
                        window.within(group).find_by_label("2-ply").checked(),
                        Some(true)
                    );
                    window.within(group).click(0usize, cx);
                    assert_eq!(
                        window.within(group).find_by_label("1-ply").checked(),
                        Some(true)
                    );
                    assert!(window.try_find("halfMoves").is_none());
                    window.click("rollout-full", cx);
                } else {
                    assert!(window.try_find("rollout-depth").is_none());
                }
                assert_eq!(window.find("halfMoves").value(), Some("5"));
                window.click("halfMoves", cx);
                window.press("cmd-a", cx);
                window.input("12", cx);
                window.click("rollout-full", cx);
                assert_eq!(window.find("rollout-full").checked(), Some(true));
                assert!(window.try_find("halfMoves").is_none());
                window.click("rollout-full", cx);
                assert_eq!(window.find("halfMoves").value(), Some("12"));
            })
            .unwrap();
        }
    }

    #[gpui_kit::test]
    fn saved_rollout_radios_track_the_selected_job_across_updates(cx: &mut TestAppContext) {
        let (sender, receiver) = std::sync::mpsc::channel();
        let _loaded = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            cx.observe_new(move |dialog: &mut LocalDialog, _, cx| {
                dialog.loaded = true;
                dialog.error = None;
                sender.send(cx.entity()).unwrap();
                cx.notify();
            })
        });
        let group = "rollout-saved-runs";
        for move_id in [None, Some(Uuid::new_v4())] {
            let (window, _) = cx.update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    cx.new(|_| gpui_kit::Empty)
                })
                .unwrap()
            });
            cx.update_window(window, |_, window, cx| {
                open(None, move_id, vec![], None, window, cx)
            })
            .unwrap();
            let dialog = receiver.try_recv().unwrap();
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                assert!(window.try_find(group).is_none());
                let position = Uuid::new_v4();
                let running = sample_job(position, "running", None, None);
                let mut other = sample_job(position, "running", None, None);
                other.created_at = running.created_at;
                let other_id = other.id;
                let cancelled = sample_job(position, "failed", None, Some("Cancelled by user"));
                let cancelled_label = format!(
                    "NeonGammon · {} · Cancelled · 40%",
                    format_datetime_short_local(current_locale(cx), cancelled.created_at)
                );
                dialog.update(cx, |dialog, cx| {
                    dialog.selected_job = Some(running.id);
                    dialog.jobs = vec![running, other, cancelled];
                    cx.notify();
                });
                window.render_frame(cx);
                assert_eq!(window.within(group).find(0usize).checked(), Some(true));
                assert!(window.try_find("rollout-cancel").is_some());
                window.within(group).click(1usize, cx);
                assert_eq!(dialog.read(cx).selected_job, Some(other_id));
                dialog.update(cx, |dialog, cx| {
                    dialog.jobs[1].progress = 70;
                    dialog.jobs.swap(0, 1);
                    cx.notify();
                });
                window.render_frame(cx);
                assert_eq!(window.within(group).find(0usize).checked(), Some(true));
                assert_eq!(window.within(group).find(1usize).checked(), Some(false));
                window.within(group).click(2usize, cx);
                assert_eq!(
                    window
                        .within(group)
                        .find_by_label(&cancelled_label)
                        .checked(),
                    Some(true)
                );
                assert!(window.try_find("rollout-cancel").is_none());
            })
            .unwrap();
        }
    }

    #[gpui_kit::test]
    async fn checker_rollout_search_keeps_the_two_plays_distinct(cx: &mut TestAppContext) {
        let ((window, _), _loaded) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            let loaded = cx.observe_new(|dialog: &mut LocalDialog, _, cx| {
                let pos = dialog.pos.as_ref().unwrap();
                dialog.choices = ["8/5 6/5", "24/21 24/23", "13/10 24/23"]
                    .into_iter()
                    .enumerate()
                    .map(|(index, notation)| RolloutChoice {
                        notation: notation.into(),
                        board: project_move(
                            pos.board.as_slice().try_into().unwrap(),
                            0,
                            &[3, 1],
                            notation,
                        )
                        .after_board()
                        .unwrap()
                        .to_vec(),
                        played: index == 0,
                    })
                    .collect();
                dialog.selected = defaults(pos, &dialog.ranked, &dialog.choices);
                dialog.loaded = true;
                dialog.error = None;
                cx.notify();
            });
            (
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    cx.new(|_| gpui_kit::Empty)
                })
                .unwrap(),
                loaded,
            )
        });
        let (a, b) = ("rollout-choice-a", "rollout-choice-b");
        let labels = cx
            .update_window(window, |_, window, cx| {
                let pos = sample_position(Uuid::new_v4(), 1, 1);
                let labels = ["8/5 6/5", "24/21 24/23", "13/10 24/23"]
                    .map(|notation| candidate_notation(current_locale(cx), &pos, notation));
                open(
                    Some(pos),
                    None,
                    vec!["24/21 24/23".into()],
                    None,
                    window,
                    cx,
                );
                labels
            })
            .unwrap();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(a).value(), Some(labels[0].as_str()));
            assert_eq!(window.find(b).value(), Some(labels[1].as_str()));
            window.click(b, cx);
        })
        .unwrap();
        // Trying A's play leaves B unchanged. Once B moves, its old play is available to A.
        for (slot, query, expected) in [(b, 0, 1), (b, 2, 2), (a, 1, 1)] {
            cx.update_window(window, |_, window, cx| {
                if slot == a {
                    window.click(a, cx);
                }
                window.press("cmd-a", cx);
                window.input(&labels[query], cx);
            })
            .unwrap();
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(150));
            cx.update_window(window, |_, window, cx| window.press("enter", cx))
                .unwrap();
            cx.run_until_parked();
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                assert_eq!(window.find(slot).value(), Some(labels[expected].as_str()));
                assert_ne!(window.find(a).value(), window.find(b).value());
            })
            .unwrap();
        }
    }

    #[gpui_kit::test]
    fn the_engine_choice_reaches_the_request(cx: &mut TestAppContext) {
        let (sender, receiver) = std::sync::mpsc::channel();
        let _loaded = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            cx.observe_new(move |dialog: &mut LocalDialog, _, cx| {
                if let Some(pos) = dialog.pos.as_ref() {
                    dialog.choices = ["8/5 6/5", "24/21 24/23"]
                        .into_iter()
                        .map(|notation| RolloutChoice {
                            notation: notation.into(),
                            board: project_move(
                                pos.board.as_slice().try_into().unwrap(),
                                0,
                                &[3, 1],
                                notation,
                            )
                            .after_board()
                            .unwrap()
                            .to_vec(),
                            played: false,
                        })
                        .collect();
                    dialog.selected = [Some(0), Some(1)];
                }
                dialog.loaded = true;
                dialog.error = None;
                sender.send(cx.entity()).unwrap();
                cx.notify();
            })
        });
        let (group, cubeful) = ("rollout-engine", "rollout-cubeful");
        for checker in [true, false] {
            let (window, _) = cx.update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    cx.new(|_| gpui_kit::Empty)
                })
                .unwrap()
            });
            cx.update_window(window, |_, window, cx| {
                let pos = checker.then(|| sample_position(Uuid::new_v4(), 1, 1));
                let move_id = (!checker).then(Uuid::new_v4);
                open(pos, move_id, vec![], None, window, cx);
            })
            .unwrap();
            let dialog = receiver.try_recv().unwrap();
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                // NeonGammon, as before, until TachiAI is picked.
                assert_eq!(
                    window.within(group).find_by_label("NeonGammon").checked(),
                    Some(true)
                );
                assert!(window.try_find(cubeful).is_none());
                let request = dialog.read(cx).request(cx).unwrap();
                assert_eq!(
                    (request.engine.as_deref(), request.cubeful),
                    (Some("neongammon"), None)
                );
                window.within(group).click(1usize, cx);
                window.render_frame(cx);
                assert_eq!(
                    window.within(group).find_by_label("TachiAI").checked(),
                    Some(true)
                );
                // Only checker plays choose between cubeless and cubeful trials.
                assert_eq!(window.try_find(cubeful).is_some(), checker);
                let request = dialog.read(cx).request(cx).unwrap();
                assert_eq!(
                    (request.engine.as_deref(), request.cubeful),
                    (Some("tachiai"), checker.then_some(false))
                );
                if checker {
                    window.click(cubeful, cx);
                    window.render_frame(cx);
                    assert_eq!(window.find(cubeful).checked(), Some(true));
                    let request = dialog.read(cx).request(cx).unwrap();
                    assert_eq!(request.cubeful, Some(true));
                }
                // PureTD rolls out with variance reduction and needs no cubeful toggle.
                window.within(group).click(2usize, cx);
                window.render_frame(cx);
                assert_eq!(
                    window.within(group).find_by_label("PureTD").checked(),
                    Some(true)
                );
                assert!(window.try_find(cubeful).is_none());
                let request = dialog.read(cx).request(cx).unwrap();
                assert_eq!(
                    (request.engine.as_deref(), request.cubeful),
                    (Some("puretd"), None)
                );
                // The settings no longer move a choice the user made.
                dialog.update(cx, |dialog, _| {
                    dialog.engines_read(Vec::new(), Some("neongammon"))
                });
                assert_eq!(dialog.read(cx).engine, Some(MatchAnalysisEngine::Puretd));
                // Until the installed engines are known no engine is shown
                // as chosen and no rollout starts.
                dialog.update(cx, |dialog, cx| {
                    dialog.engine = None;
                    cx.notify();
                });
                window.render_frame(cx);
                for engine in ["NeonGammon", "TachiAI", "PureTD"] {
                    assert_ne!(
                        window.within(group).find_by_label(engine).checked(),
                        Some(true)
                    );
                }
                assert!(window.try_find(cubeful).is_none());
                assert!(window.find("rollout-engines-reading").visible());
                assert_eq!(window.find("rollout-start").disabled(), Some(true));
                assert!(dialog.read(cx).request(cx).is_none());
                dialog.update(cx, |dialog, cx| {
                    dialog.engines_read(Vec::new(), Some("tachiai"));
                    cx.notify();
                });
                window.render_frame(cx);
                assert_eq!(
                    window.within(group).find_by_label("TachiAI").checked(),
                    Some(true)
                );
                assert!(window.try_find("rollout-engines-reading").is_none());
                assert_ne!(window.find("rollout-start").disabled(), Some(true));
            })
            .unwrap();
        }
    }

    #[test]
    fn a_rollout_starts_on_the_analysis_engine_when_it_rolls_out() {
        let info = |id: &str, available| EngineInfo {
            id: id.into(),
            name: id.into(),
            available,
            version: None,
            fork: None,
            plies: vec![1, 2],
            max_parallel_threads: None,
        };
        let all = [
            info("gnubg", true),
            info("neongammon", true),
            info("tachiai", true),
            info("puretd", true),
        ];
        let (native, tachi, puretd) = (
            MatchAnalysisEngine::NeonGammonNative,
            MatchAnalysisEngine::Tachiai,
            MatchAnalysisEngine::Puretd,
        );
        assert_eq!(default_engine(&all, Some("tachiai")), tachi);
        assert_eq!(default_engine(&all, Some("puretd")), puretd);
        assert_eq!(default_engine(&all, Some("neongammon")), native);
        // GNUbg does not roll out: the first installed engine that does.
        assert_eq!(default_engine(&all, Some("gnubg")), native);
        assert_eq!(default_engine(&all, None), native);
        let no_native = [
            info("neongammon", false),
            info("tachiai", true),
            info("puretd", true),
        ];
        assert_eq!(default_engine(&no_native, Some("neongammon")), tachi);
        let only_puretd = [
            info("neongammon", false),
            info("tachiai", false),
            info("puretd", true),
        ];
        assert_eq!(default_engine(&only_puretd, Some("neongammon")), puretd);
        let no_tachi = [
            info("neongammon", true),
            info("tachiai", false),
            info("puretd", false),
        ];
        assert_eq!(default_engine(&no_tachi, Some("tachiai")), native);
        let none = [
            info("neongammon", false),
            info("tachiai", false),
            info("puretd", false),
        ];
        assert_eq!(default_engine(&none, Some("tachiai")), native);
        // Before the engines are known, nothing is ruled out.
        assert_eq!(default_engine(&[], Some("tachiai")), tachi);
        assert_eq!(default_engine(&[], Some("puretd")), puretd);
        assert!(rollout_engine_available(&all, native));
        assert!(rollout_engine_available(&all, puretd));
        assert!(!rollout_engine_available(&no_native, native));
    }

    #[test]
    fn saved_rollouts_name_their_engine() {
        let snapshot = |id: &str| EngineSnapshot {
            engine_id: id.into(),
            gnubg_path: "gnubg".into(),
            engine_version: None,
            gnubg_threads: None,
            gnubg_move_filter: None,
            neongammon: None,
            tachiai: None,
            puretd: None,
        };
        assert_eq!(
            job_engine(&snapshot("neongammon")),
            ("NeonGammon", "neongammon")
        );
        assert_eq!(job_engine(&snapshot("tachiai")), ("TachiAI", "tachiai"));
        assert_eq!(job_engine(&snapshot("puretd")), ("PureTD", "puretd"));
    }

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
