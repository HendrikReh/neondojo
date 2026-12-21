//! Open the recorded occurrence, preserving game and checker/cube identity.
//! A learning review is not an Analysis job and has no job UUID for deck cards.
use super::*;
use crate::workspaces::study::reports::{build_learning_review_positions, review_decision_key};
use neondojo::match_analysis::Decision;
use neondojo_i18n::{format_decimal, localize_decision};

#[derive(Clone, Copy)]
enum Target {
    History(usize),
    Reviewed(i32, i32),
}

fn largest_losses(s: &PlaySession) -> Vec<(i32, &Decision)> {
    let mut ranked: Vec<_> = s
        .review
        .iter()
        .flat_map(|review| &review.games)
        .flat_map(|game| game.decisions.iter().map(move |d| (game.game_no, d)))
        .filter(|(_, d)| {
            (s.is_human_vs_human() || s.human_player == d.player)
                && d.evaluation_status == "evaluated"
                && d.equity_loss.is_finite()
                && d.equity_loss > 0.
        })
        .collect();
    ranked.sort_by(|(_, a), (_, b)| b.equity_loss.total_cmp(&a.equity_loss));
    ranked.truncate(3);
    ranked
}

impl PlayWorkspace {
    fn open_for_study(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if !matches!(s.phase, PlayPhase::MatchOver) && !is_money_game_finished(Some(&s)) {
            return;
        }
        let Some(mid) = s.library_match_id else {
            return;
        };
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let (id, version) = (s.id, s.version);
        let review = if matches!(target, Target::Reviewed(..)) {
            s.review.clone()
        } else {
            None
        };
        let read = TokioBridge::read(cx, move || async move {
            let snapshots = facade.play_history(id, version).await?;
            let invalid = neondojo::domain_error::DomainError::missing;
            if snapshots.session_id != id || snapshots.version != version {
                return Err(invalid());
            }
            let index = match target {
                Target::History(index) => index,
                Target::Reviewed(game, decision) => {
                    build_learning_review_positions(
                        review.as_ref().ok_or_else(invalid)?,
                        &snapshots,
                    )
                    .get(&review_decision_key(game, decision))
                    .ok_or_else(invalid)?
                    .history_index
                }
            };
            let snap = snapshots.items.get(index).ok_or_else(invalid)?;
            let catalog = facade.get_move_catalog(mid, snap.game_no).await?;
            let recorded = catalog
                .items
                .into_iter()
                .find(|r| {
                    r.match_uuid == mid
                        && r.game_no == snap.game_no
                        && r.move_no == snap.move_no
                        && r.kind == snap.kind
                        && r.player == snap.before.player
                        && r.board == snap.before.board
                })
                .ok_or_else(invalid)?;
            Ok(recorded)
        });
        // The stored task owns the read, so a newer request drops both.
        self.study_read = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |ws, _, cx| {
                if !ws.visible
                    || !ws.learning_review_open
                    || !ws
                        .session(cx)
                        .is_some_and(|s| (s.id, s.version) == (id, version))
                {
                    return;
                }
                match format_facade_task_result(current_locale(cx), result) {
                    Ok(recorded) => {
                        let event = if let Some(position_id) = recorded.position_uuid {
                            WorkspaceEvent::OpenMatchInAnalysis {
                                match_id: mid,
                                game_no: Some(recorded.game_no),
                                position_id: Some(position_id),
                                decision_no: None,
                            }
                        } else {
                            WorkspaceEvent::OpenRecordedMoveInAnalysis {
                                match_id: mid,
                                game_no: recorded.game_no,
                                move_id: recorded.id,
                            }
                        };
                        cx.emit(event);
                    }
                    Err(err) => cx.emit(WorkspaceEvent::ShowNotice(AppNotice {
                        id: "play-study-unavailable".into(),
                        kind: BannerKind::Error,
                        title: None,
                        message: AppNoticeText::Literal(err.into()),
                        dismissible: true,
                    })),
                }
            });
        }));
    }

    pub(super) fn debrief(
        &self,
        s: &PlaySession,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = current_locale(cx);
        let t = |key| I18n::t(locale, "play", key);
        let mut panel = div().id("play-debrief").test_support().v_flex().gap(px(6.));
        let ranked = largest_losses(s);
        let mut marks: Vec<_> = self
            .marks
            .iter()
            .copied()
            .filter(|(id, game, i)| {
                *id == s.id && *i < s.history.len() && (s.match_length != 0 || *game == s.game_no)
            })
            .collect();
        marks.sort_unstable();
        if ranked.is_empty() && marks.is_empty() {
            return panel.into_any_element();
        }
        let line = |label: String, target: Target, key: String| {
            div()
                .h_flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .text_label()
                        .tabular_nums()
                        .text_color(p.text)
                        .child(label),
                )
                .when(s.library_match_id.is_some(), |row| {
                    row.child(
                        ActionButton::new(SharedString::from(key))
                            .icon(ActionIconName::Open)
                            .compact()
                            .palette(p)
                            .tooltip(t("openDecision"))
                            .on_click(cx.listener(move |ws, _: &ClickEvent, window, cx| {
                                ws.open_for_study(target, window, cx)
                            })),
                    )
                })
        };
        if !ranked.is_empty() {
            panel = panel.child(
                div()
                    .text_panel()
                    .text_color(p.text)
                    .child(t("topDecisions")),
            );
            for (game, d) in ranked {
                let label = format!(
                    "{} {game} · {} · {} → {} · {}",
                    t("game"),
                    t(if d.kind == "checker" {
                        "checkers"
                    } else {
                        "cubeDecision"
                    }),
                    localize_decision(locale, &d.played),
                    localize_decision(locale, &d.best),
                    format_decimal(locale, d.equity_loss, 3, 3)
                );
                panel = panel.child(line(
                    label,
                    Target::Reviewed(game, d.decision_no),
                    format!("play-loss-{game}-{}", d.decision_no),
                ));
            }
        }
        if !marks.is_empty() {
            panel = panel.child(div().text_panel().text_color(p.text).child(t("marked")));
            for (_, game, i) in marks {
                let turn = &s.history[i];
                let start = s
                    .game_results
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .filter(|r| r.game_no < game)
                    .map(|r| r.history_index + 1)
                    .max()
                    .unwrap_or(0);
                if i < start {
                    continue;
                }
                let label = format!(
                    "★ {} {game} · #{} · {}",
                    t("game"),
                    i - start + 1,
                    localize_decision(locale, &turn.notation)
                );
                panel = panel.child(line(label, Target::History(i), format!("play-mark-{i}")));
            }
        }
        panel
            .child(div().text_meta().text_color(p.muted).child(t("cardHelp")))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::play::tests::make_session;
    use gpui_kit::{AppContext, WindowOptions};
    use neondojo::play::PlayMode;
    use std::{cell::RefCell, rc::Rc};

    #[gpui_kit::test]
    async fn interrupted_export_and_study_link_show_one_error(cx: &mut gpui_kit::TestAppContext) {
        let mut session = make_session(PlayPhase::MatchOver, PlayMode::Coach);
        session.library_match_id = Some(Uuid::new_v4());
        let notices = Rc::new(RefCell::new(Vec::new()));
        let seen = notices.clone();
        let (window, play) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            crate::app_context::connect_interrupted_test_backend(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let play = cx.new(|cx| PlayWorkspace::new_for_test(window, cx));
                cx.subscribe(&play, move |_, event: &WorkspaceEvent, cx| {
                    if let WorkspaceEvent::ShowNotice(notice) = event {
                        seen.borrow_mut()
                            .push((notice.id.to_string(), notice.message.resolve(cx)));
                    }
                })
                .detach();
                play
            })
            .unwrap()
        });
        // Accepting a session resets the review, so let that finish first.
        play.update(cx, |ws, cx| {
            ws.session_entity.update(cx, |entity, cx| {
                entity.set_session_for_test(session, false, cx);
            });
        });
        cx.run_until_parked();
        notices.borrow_mut().clear();
        cx.update_window(window, |_, window, cx| {
            play.update(cx, |ws, cx| {
                ws.visible = true;
                ws.learning_review_open = true;
                ws.export_sgf(window, cx);
                // The second click replaces the first, which must not report an error.
                ws.open_for_study(Target::History(0), window, cx);
                ws.open_for_study(Target::History(0), window, cx);
            });
        })
        .unwrap();
        cx.run_until_parked();
        let mut notices = notices.take();
        notices.sort();
        let message = I18n::t(neondojo_i18n::Locale::En, "app", "error.taskInterrupted");
        assert_eq!(
            notices,
            [
                ("play-sgf-error".to_string(), message.into()),
                ("play-study-unavailable".to_string(), message.into()),
            ]
        );
    }
}
