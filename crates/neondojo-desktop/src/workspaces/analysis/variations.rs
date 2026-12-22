//! Two isolated checker lines. Only the original occurrence and legal steps
//! cross the engine boundary. The primary board and the saved review never move.
use super::*;
use crate::{
    i18n::current_locale,
    theme::{NeonPalette, NeonTypographyExt},
    ui::action_button::ActionButton,
};
use neondojo::variation::{Evaluation, Line, Request, Turn};
use neondojo_i18n::{I18n, format_equity, format_ply, localize_decision};
use neondojo_rules::backgammon::ids::{Field, MatchId};

#[derive(Default)]
pub(super) struct Variations {
    pub visible: bool,
    pins: [Option<Pin>; 2],
    error: Option<String>,
}

enum PinEvaluation {
    Checker(neondojo::engine::Analysis),
    Rolls(state::DiceDistributionSnapshot),
}

struct Pin {
    source: Position,
    line: Line,
    current: Position,
    board: Entity<BoardView>,
    choices: Rc<Vec<(String, [i32; 26])>>,
    moves: Vec<String>,
    result: Option<PinEvaluation>,
    pending: Option<Task<()>>,
    failure: Option<String>,
    choose_roll: bool,
}

impl Pin {
    fn sync(&mut self, players: [SharedString; 2], cx: &mut App) {
        self.pending = None;
        self.failure = None;
        self.result = None;
        let mut current = match self.line.project(&self.source) {
            Ok(pos) => pos,
            Err(error) => {
                self.failure = Some(error.to_string());
                return;
            }
        };
        self.choices = Rc::new(session::legal_plays(&current));
        if self.choose_roll || self.choices.is_empty() {
            current.dice.clear();
            if let Some(mid) = neondojo_rules::backgammon::ids::hide_dice(&current.gnubg_match_id) {
                current.gnubg_match_id = mid;
            }
        }
        board_pane::sync_board_view(
            &self.board,
            Some(&current),
            None,
            &Default::default(),
            [&players[0], &players[1]],
            cx,
        );
        self.current = current;
    }

    fn advance(&mut self, route: String, after: [i32; 26]) {
        self.line.turns.push(Turn {
            dice: self.line.dice,
            after,
        });
        self.moves.push(route);
        self.choose_roll = true;
    }
}

impl AnalysisWorkspace {
    fn pin_position(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(pos) = self
            .active_position()
            .filter(|_| self.selected_checker_decision().is_some())
            .cloned()
        else {
            return;
        };
        let Ok(dice) = pos.dice.as_slice().try_into() else {
            return;
        };
        let ctx = cx.try_global::<DesktopAppContext>();
        let atlas = ctx.map(|c| c.board_atlas.clone()).unwrap_or_default();
        let config = ctx.map(|c| c.board_config.clone()).unwrap_or_default();
        let board = cx.new(|cx| {
            let mut board = BoardView::new(
                if index == 0 {
                    "variation-a"
                } else {
                    "variation-b"
                },
                atlas,
            );
            board.set_theme_config(config, cx);
            crate::app_context::bind_localized_board_labels(&mut board, cx);
            board
        });
        let mut pin = Pin {
            source: pos.clone(),
            current: pos.clone(),
            board,
            choices: Default::default(),
            line: Line {
                origin: pos.id,
                turns: vec![],
                dice,
                away: None,
            },
            moves: vec![],
            result: None,
            pending: None,
            failure: None,
            choose_roll: false,
        };
        self.variations.error = None;
        if self.preview.mode != BoardViewMode::Before {
            let route = self
                .preview
                .candidate
                .as_ref()
                .map_or(pos.notation.as_str(), |c| c.route.as_str());
            let key = candidate_data::board_key(&pos, route);
            let Some((_, board)) = session::legal_plays(&pos)
                .into_iter()
                .find(|(_, after)| format!("board:{after:?}") == key)
            else {
                self.variations.error =
                    Some(I18n::t(current_locale(cx), "candidate", "invalidPin").into());
                cx.notify();
                return;
            };
            pin.advance(route.to_owned(), board);
        }
        pin.sync(self.player_names(cx), cx);
        self.variations.pins[index] = Some(pin);
        cx.notify();
    }

    fn change_pin(&mut self, index: usize, cx: &mut Context<Self>, change: impl FnOnce(&mut Pin)) {
        let players = self.player_names(cx);
        if let Some(pin) = self.variations.pins[index].as_mut() {
            change(pin);
            pin.sync(players, cx);
            cx.notify();
        }
    }

    fn evaluate_pin(&mut self, index: usize, all_rolls: bool, cx: &mut Context<Self>) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let engine = self.calculation_engine(cx);
        let Some(pin) = self.variations.pins[index].as_mut() else {
            return;
        };
        if pin.pending.is_some() || pin.choices.is_empty() || (pin.choose_roll && !all_rolls) {
            return;
        }
        let query = Request {
            line: pin.line.clone(),
            engine,
            all_rolls,
        };
        pin.result = None;
        pin.failure = None;
        let read = TokioBridge::read(
            cx,
            move || async move { facade.evaluate_variation(query).await },
        );
        pin.pending = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |ws, cx| {
                let Some(pin) = ws.variations.pins[index].as_mut() else {
                    return;
                };
                pin.pending = None;
                match result {
                    Ok(Ok(evaluation)) => {
                        pin.result = Some(match evaluation {
                            Evaluation::Checker(a) => PinEvaluation::Checker(a),
                            Evaluation::Rolls(d) => PinEvaluation::Rolls(d.into()),
                        });
                    }
                    Ok(Err(err)) => {
                        pin.failure =
                            Some(crate::i18n::format_domain_error(current_locale(cx), &err))
                    }
                    Err(err) => pin.failure = Some(err.to_string()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn pin_controls(
        &self,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let locale = current_locale(cx);
        let enabled =
            self.selected_checker_decision().is_some() && self.preview.hypothetical_dice.is_none();
        let pinned = self.variations.pins.iter().any(Option::is_some);
        if !enabled && !pinned && self.variations.error.is_none() {
            return None;
        }
        let controls = div()
            .h_flex()
            .gap(px(4.))
            .items_center()
            .when(enabled, |el| {
                el.children(["A", "B"].into_iter().enumerate().map(|(index, name)| {
                    ActionButton::new(SharedString::from(format!("pin-{name}")))
                        .palette(p)
                        .label(format!(
                            "{} {name}",
                            I18n::t(locale, "candidate", "pinPosition")
                        ))
                        .toggle(self.variations.pins[index].is_some())
                        .tooltip(I18n::t(locale, "candidate", "pinHelp"))
                        .on_click(cx.listener(move |ws, _, _, cx| ws.pin_position(index, cx)))
                }))
            })
            .when(pinned, |el| {
                el.child(
                    ActionButton::new("variations-open")
                        .label(I18n::t(locale, "candidate", "explore"))
                        .palette(p)
                        .on_click(cx.listener(|ws, _, _, cx| {
                            ws.variations.visible = true;
                            cx.notify();
                        })),
                )
            })
            .when_some(self.variations.error.clone(), |el, err| {
                el.child(div().text_meta().text_color(p.danger_text).child(err))
            });
        Some(controls)
    }

    pub(super) fn variation_view(
        &self,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let locale = current_locale(cx);
        let t = |key| I18n::t(locale, "candidate", key);
        let players = self.player_names(cx);
        let toolbar = div()
            .h_flex()
            .items_center()
            .gap(px(8.))
            .child(
                ActionButton::new("return-analysis")
                    .label(t("backAnalysis"))
                    .palette(p)
                    .on_click(cx.listener(|ws, _, _, cx| {
                        ws.variations.visible = false;
                        cx.notify();
                    })),
            )
            .child(
                ActionButton::new("clear-pins")
                    .label(t("clearPins"))
                    .palette(p)
                    .on_click(cx.listener(|ws, _, _, cx| {
                        ws.variations = Default::default();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .text_meta()
                    .text_color(p.muted)
                    .child(t("variationHelp")),
            );
        let mut columns = div().h_flex().flex_1().min_h(px(0.)).gap(px(12.));
        for (index, slot) in self.variations.pins.iter().enumerate() {
            let Some(pin) = slot else {
                columns = columns.child(
                    div()
                        .flex_1()
                        .text_meta()
                        .text_color(p.muted)
                        .child(t("noPin")),
                );
                continue;
            };
            let name = if index == 0 { "A" } else { "B" };
            let id = |control: &str| SharedString::from(format!("variation-{name}-{control}"));
            let pos = &pin.current;
            let context = MatchId::decode(&pos.gnubg_match_id);
            let score = context
                .map(|mid| {
                    format!(
                        "{}–{} / {}",
                        mid.get(Field::SCORE_0),
                        mid.get(Field::SCORE_1),
                        mid.get(Field::LENGTH)
                    )
                })
                .unwrap_or_default();
            let title = format!(
                "{name} · {} {} · #{}   {score}   {} · {}",
                t("recordedGame"),
                pos.game_no,
                pos.ply,
                t("onRoll"),
                players[pos.player as usize]
            );
            let mut column = div()
                .id(id("column"))
                .v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .gap(px(6.))
                .p(px(8.))
                .bg(p.surface)
                .overflow_y_scroll()
                .child(div().text_color(p.text).child(title))
                .child(
                    div()
                        .h(px((self.last_viewport_width * 0.28).clamp(240., 520.)))
                        .flex_shrink_0()
                        .child(pin.board.clone()),
                )
                .when(!pin.moves.is_empty(), |el| {
                    el.child(
                        div()
                            .text_meta()
                            .text_color(p.muted)
                            .child(pin.moves.join(" → ")),
                    )
                })
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap(px(4.))
                        .items_center()
                        .child(
                            ActionButton::new(id("undo"))
                                .label(t("lineUndo"))
                                .palette(p)
                                .disabled(pin.line.turns.is_empty())
                                .on_click(cx.listener(move |ws, _, _, cx| {
                                    ws.change_pin(index, cx, |pin| {
                                        if let Some(turn) = pin.line.turns.pop() {
                                            pin.line.dice = turn.dice;
                                            pin.moves.pop();
                                            pin.choose_roll = false;
                                        }
                                    })
                                })),
                        )
                        .child(
                            ActionButton::new(id("reset"))
                                .label(t("lineReset"))
                                .palette(p)
                                .on_click(cx.listener(move |ws, _, _, cx| {
                                    ws.change_pin(index, cx, |pin| {
                                        pin.moves.clear();
                                        pin.line.turns.clear();
                                        pin.line.away = None;
                                        pin.choose_roll = false;
                                        pin.line.dice.copy_from_slice(&pin.source.dice);
                                    })
                                })),
                        )
                        .child(div().text_meta().text_color(p.muted).child(t("awayScore")))
                        .children(
                            [None, Some([2, 4]), Some([3, 3]), Some([4, 2])]
                                .into_iter()
                                .enumerate()
                                .map(|(i, away)| {
                                    ActionButton::new(id(&format!("score-{i}")))
                                        .label(
                                            away.map(|[a, b]| format!("{a}–{b}"))
                                                .unwrap_or_else(|| t("originalScore").into()),
                                        )
                                        .active(pin.line.away == away)
                                        .palette(p)
                                        .on_click(cx.listener(move |ws, _, _, cx| {
                                            ws.change_pin(index, cx, |pin| pin.line.away = away)
                                        }))
                                }),
                        ),
                );
            if pin.choices.is_empty() && pin.failure.is_none() {
                column = column.child(t("terminal"));
            } else {
                column = column
                    .child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(3.))
                            .child(div().text_meta().text_color(p.muted).child(t("nextRoll")))
                            .children((1..=6).flat_map(|a| (a..=6).map(move |b| [a, b])).map(
                                |dice| {
                                    let label = format!("{}–{}", dice[0], dice[1]);
                                    ActionButton::new(id(&label))
                                        .label(label)
                                        .active(
                                            !pin.choose_roll
                                                && state::same_roll(pin.line.dice, dice),
                                        )
                                        .palette(p)
                                        .on_click(cx.listener(move |ws, _, _, cx| {
                                            ws.change_pin(index, cx, |pin| {
                                                pin.choose_roll = false;
                                                pin.line.dice = dice;
                                            })
                                        }))
                                },
                            )),
                    )
                    .child(
                        div()
                            .h_flex()
                            .gap(px(5.))
                            .items_center()
                            .children([false, true].map(|all| {
                                ActionButton::new(id(if all { "rolls" } else { "eval" }))
                                    .label(t(if all {
                                        "rollsForPlayer"
                                    } else {
                                        "evaluateLine"
                                    }))
                                    .palette(p)
                                    .disabled(pin.pending.is_some() || (!all && pin.choose_roll))
                                    .on_click(cx.listener(move |ws, _, _, cx| {
                                        ws.evaluate_pin(index, all, cx)
                                    }))
                            }))
                            .when(pin.pending.is_some(), |el| {
                                el.child(I18n::t(locale, "workspace", "loading"))
                            }),
                    );
            }
            match &pin.result {
                Some(PinEvaluation::Checker(analysis)) => {
                    let unit = match analysis.cube_enabled {
                        Some(true) => "cubefulUnit",
                        Some(false) => "cubelessUnit",
                        None => "unknownUnit",
                    };
                    column = column
                        .child(div().text_meta().text_color(p.text).child(format!(
                            "{} · {}",
                            crate::review::clean_engine_label(&analysis.engine),
                            t(unit)
                        )))
                        .children(analysis.candidates.iter().take(5).map(|c| {
                            div()
                                .h_flex()
                                .justify_between()
                                .text_meta()
                                .text_color(p.text)
                                .child(localize_decision(locale, &c.notation))
                                .child(format!(
                                    "{} · {}",
                                    format_equity(locale, c.equity),
                                    format_ply(locale, c.plies.unwrap_or(analysis.plies) as u32)
                                ))
                        }));
                }
                Some(PinEvaluation::Rolls(dist)) => {
                    let entity = cx.entity();
                    column = column
                        .child(div().text_meta().text_color(p.text).child(format!(
                            "{} · {} · Ø {}",
                            crate::review::clean_engine_label(&dist.engine),
                            format_ply(locale, dist.plies as u32),
                            format_equity(locale, dist.mean_equity)
                        )))
                        .child(candidates::roll_grid(
                            dist,
                            candidates::DiceMetric::Equity,
                            None,
                            (!pin.choose_roll).then_some(pin.line.dice),
                            Rc::new(move |dice, _, _, cx| {
                                entity.update(cx, |ws, cx| {
                                    ws.change_pin(index, cx, |pin| {
                                        pin.choose_roll = false;
                                        pin.line.dice = dice.map(i32::from);
                                    })
                                });
                            }),
                            locale,
                            p,
                        ));
                }
                None => {}
            }
            if !pin.choose_roll && !pin.choices.is_empty() {
                let options = pin.choices.clone();
                let entity = cx.entity();
                column =
                    column.child(
                        gpui_kit::uniform_list(id("plays"), options.len(), move |range, _, _| {
                            range
                                .map(|i| {
                                    let (route, after) = options[i].clone();
                                    let entity = entity.clone();
                                    div()
                                        .h(px(32.))
                                        .child(
                                            ActionButton::new(SharedString::from(format!(
                                                "line-{index}-{i}"
                                            )))
                                            .label(localize_decision(locale, &route))
                                            .palette(p)
                                            .on_click(move |_, _, cx| {
                                                entity.update(cx, |ws, cx| {
                                                    ws.change_pin(index, cx, |pin| {
                                                        pin.advance(route.clone(), after)
                                                    })
                                                })
                                            }),
                                        )
                                        .into_any_element()
                                })
                                .collect()
                        })
                        .h(px(160.))
                        .flex_shrink_0(),
                    );
            }
            columns = columns.child(column.when_some(pin.failure.clone(), |el, err| {
                el.child(div().text_color(p.danger_text).child(err))
            }));
        }
        div()
            .id("analysis-variations")
            .test_support()
            .size_full()
            .v_flex()
            .p(px(12.))
            .gap(px(8.))
            .bg(p.bg)
            .child(toolbar)
            .child(columns)
            .into_any_element()
    }
}
