//! Pip counts, score variants and timed preview dialogs.

use super::*;

impl StudyWorkspace {
    pub(super) fn open_pips_modal(
        &mut self,
        card: CardQuestion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let board_view = cx.new(|cx| themed_board("study-pips-board", cx));
        let on_submit = Rc::new(
            move |card_id: Uuid,
                  counts: [i32; 2],
                  st: Entity<PipPracticeModalState>,
                  _: &mut Window,
                  cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task = TokioBridge::write(cx, move || async move {
                    facade.check_card_pips(PipAnswer { card_id, counts }).await
                });
                cx.spawn(async move |cx| {
                    let res = task.await;
                    cx.update(|cx| {
                        st.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(Ok(pip_res)) => s.result = Some(pip_res),
                                Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                                Err(err) => s.error = Some(format_task_interruption(locale, &err)),
                            }
                            cx.notify();
                        });
                    });
                })
                .detach();
            },
        );
        open_pip_practice_modal(card, board_view, on_submit, window, cx);
    }

    pub(super) fn open_score_variants(
        &mut self,
        card_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        Self::score_variants_for_card(card_id, window, cx);
    }

    pub(crate) fn score_variants_for_card(card_id: Uuid, window: &mut Window, cx: &mut App) {
        let board_view = cx.new(|cx| themed_board("study-score-variants-board", cx));
        let state = cx.new(|_| ScoreVariantsModalState {
            card_id,
            practice: None,
            index: 0,
            evaluation: None,
            loading: true,
            busy: false,
            error: None,
            board_view,
        });

        if let Some(facade) = Self::facade(cx) {
            let st_load = state.clone();
            let locale = current_locale(cx);
            let task = TokioBridge::write(cx, move || async move {
                facade.start_score_variants(card_id).await
            });
            cx.spawn(async move |cx| {
                let res = task.await;
                cx.update(|cx| {
                    st_load.update(cx, |s, cx| {
                        s.loading = false;
                        match res {
                            Ok(Ok(pr)) => {
                                s.practice = Some(pr);
                                s.sync_board(cx);
                            }
                            Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                            Err(err) => s.error = Some(format_task_interruption(locale, &err)),
                        }
                        cx.notify();
                    });
                });
            })
            .detach();
        } else {
            state.update(cx, |s, _| s.loading = false);
        }

        let on_answer = Rc::new(
            move |st: Entity<ScoreVariantsModalState>,
                  answer: PracticeAnswer,
                  _: &mut Window,
                  cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let (card_id, practice_id, index) = {
                    let s = st.read(cx);
                    let Some(pr) = &s.practice else {
                        return;
                    };
                    (s.card_id, pr.id, s.index)
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task = TokioBridge::write(cx, move || async move {
                    facade
                        .score_practice_variants(
                            card_id,
                            ScoreAnswer {
                                index,
                                practice_id,
                                answer,
                            },
                        )
                        .await
                });
                cx.spawn(async move |cx| {
                    let res = task.await;
                    cx.update(|cx| {
                        st.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(Ok(eval)) => s.evaluation = Some(eval),
                                Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                                Err(err) => s.error = Some(format_task_interruption(locale, &err)),
                            }
                            cx.notify();
                        });
                    });
                })
                .detach();
            },
        );

        open_score_variants_modal(state, on_answer, window, cx);
    }

    pub(super) fn open_timed_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cards = self
            .flashcards
            .read(cx)
            .card_page
            .as_ref()
            .map(|p| {
                p.items
                    .iter()
                    .map(|i| neondojo::learning::CardBrowseItem {
                        card: i.card.clone(),
                        browse: neondojo::learning::CardBrowseContext {
                            decks: Vec::new(),
                            hold: i.browse.hold.clone(),
                            tags: i.browse.tags.clone(),
                            card_tags: i.browse.card_tags.clone(),
                            tags_version: i.browse.tags_version,
                            comment_excerpt: i.browse.comment_excerpt.clone(),
                        },
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let board_view = cx.new(|cx| themed_board("study-timed-preview-board", cx));
        let anki_face_view = cx.new(|cx| crate::anki_webview::AnkiCardFaceView::new(None, cx));
        let state = cx.new(|_| TimedPreviewModalState {
            cards,
            index: 0,
            showing_answer: false,
            running: false,
            viewed_count: 1,
            question_seconds: 8,
            answer_seconds: 4,
            current_answer: None,
            board_view,
            anki_face_view,
            timer_task: None,
            preview_task: None,
            preview_gen: 0,
        });
        state.update(cx, |s, cx| s.sync_visuals(cx));

        let step_next = Rc::new(
            move |st: Entity<TimedPreviewModalState>, _: &mut Window, cx: &mut App| {
                let facade = Self::facade(cx);
                st.update(cx, |s, cx| {
                    if s.cards.is_empty() {
                        return;
                    }
                    if !s.showing_answer {
                        s.showing_answer = true;
                        s.sync_visuals(cx);
                        if let (Some(card_id), Some(facade)) =
                            (s.cards.get(s.index).map(|c| c.card.id), facade)
                        {
                            s.preview_gen = s.preview_gen.wrapping_add(1);
                            let seq = s.preview_gen;
                            let read = TokioBridge::read(cx, move || async move {
                                facade.preview_card(card_id).await
                            });
                            s.preview_task = Some(cx.spawn(async move |this, cx| {
                                if let Ok(Ok(ans)) = read.await {
                                    let _ = this.update(cx, |s, cx| {
                                        if s.preview_gen != seq
                                            || !s.showing_answer
                                            || s.cards.get(s.index).map(|c| c.card.id)
                                                != Some(card_id)
                                        {
                                            return;
                                        }
                                        s.current_answer = Some(ans);
                                        s.sync_visuals(cx);
                                        cx.notify();
                                    });
                                }
                            }));
                        }
                        cx.notify();
                    } else {
                        s.index = (s.index + 1) % s.cards.len();
                        s.showing_answer = false;
                        s.current_answer = None;
                        s.preview_gen = s.preview_gen.wrapping_add(1);
                        s.preview_task = None;
                        s.viewed_count += 1;
                        s.sync_visuals(cx);
                        cx.notify();
                    }
                });
            },
        );

        let step_for_timer = step_next.clone();
        let on_toggle = Rc::new(
            move |st: Entity<TimedPreviewModalState>, window: &mut Window, cx: &mut App| {
                let st_loop = st.clone();
                let step_cb = step_for_timer.clone();
                st.update(cx, |s, cx| {
                    s.running = !s.running;
                    if s.running {
                        s.timer_task = Some(cx.spawn_in(window, async move |this, cx| {
                            loop {
                                let (running, delay_secs) = this
                                    .read_with(cx, |s, _| {
                                        (
                                            s.running,
                                            if s.showing_answer {
                                                s.answer_seconds
                                            } else {
                                                s.question_seconds
                                            },
                                        )
                                    })
                                    .unwrap_or((false, 4));
                                if !running {
                                    break;
                                }
                                cx.background_executor()
                                    .timer(Duration::from_secs(delay_secs.max(1)))
                                    .await;
                                let still_running = cx
                                    .update(|window, cx| {
                                        if !st_loop.read(cx).running {
                                            return false;
                                        }
                                        step_cb(st_loop.clone(), window, cx);
                                        true
                                    })
                                    .unwrap_or(false);
                                if !still_running {
                                    break;
                                }
                            }
                        }));
                    } else {
                        s.timer_task = None;
                    }
                    cx.notify();
                });
            },
        );

        open_timed_preview_modal(state, on_toggle, step_next, window, cx);
    }
}
