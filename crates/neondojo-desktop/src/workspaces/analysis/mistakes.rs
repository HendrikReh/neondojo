//! The mistakes of the match: the list on the left, its order and stepping through it.

use super::candidate_data::play_label;
use super::opening::{GameNavigation, Origin};
use super::*;
use crate::{
    review::{move_history_row::RowMarks, severity::SeverityStyle},
    theme::{NeonPalette, NeonTypographyExt},
    ui::{
        action_button::ActionButton,
        choice::{Choice, ChoiceGroup},
        icons::ActionIconName,
    },
};
use gpui_kit::{FontWeight, component::tooltip::Tooltip};
use neondojo::move_catalog::HistoryMarks;
use neondojo_i18n::{I18n, Locale, Param, format_decimal};

/// Every row of the left pane has this height.
pub(super) const ROW_HEIGHT: f32 = 48.0;

/// One decision that cost equity.
pub(super) struct Mistake {
    pub review: ReviewDecision,
    pub severity: MoveSeverity,
    /// The number of the checker move, as the list of all moves counts them. A cube
    /// action has the number of the move it belongs to.
    pub move_no: i32,
    target: AnalysisTarget,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MistakeKind {
    Checker,
    Cube,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum MistakeOrder {
    #[default]
    Cost,
    Play,
}

/// What a number in Statistics limits the list to, besides the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Narrowing {
    pub severity: MoveSeverity,
    pub kind: Option<MistakeKind>,
}

/// What the displayed analysis says about the mistakes of the match. An empty list
/// only means "none" once the decisions were evaluated.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum MistakeCoverage {
    #[default]
    Loading,
    Failed,
    NotAnalyzed,
    /// Some games or decisions have no evaluation, so there can be more mistakes.
    Partial,
    Complete,
}

/// The list for the open match. The chosen order outlives the match.
#[derive(Default)]
pub(super) struct Mistakes {
    /// In the order of play.
    pub rows: Vec<Rc<Mistake>>,
    pub coverage: MistakeCoverage,
    pub narrowing: Option<Narrowing>,
    /// The left pane shows every move of the game instead.
    pub all_moves: bool,
    pub order: MistakeOrder,
    /// The analysis the rows were read for.
    analysis_id: Option<String>,
    marks: Rc<HashMap<Uuid, HistoryMarks>>,
    marks_task: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    scrolled_to: Option<(usize, usize)>,
}

impl Mistakes {
    /// Forgets the match. The chosen order stays for the next one.
    pub(super) fn clear_match(&mut self) {
        *self = Self {
            order: self.order,
            ..Self::default()
        };
    }
}

fn label(locale: Locale, key: &'static str) -> &'static str {
    I18n::t(locale, "candidate", key)
}

/// What was saved with a decision, as the small signs in its row and in words.
pub(super) fn mark_texts(locale: Locale, marks: &HistoryMarks) -> Option<RowMarks> {
    let (signs, words): (Vec<_>, Vec<_>) = [
        (marks.note, "✎", "markNote"),
        (marks.bookmark, "★", "markBookmark"),
        (marks.card, "▣", "markCard"),
        (marks.rollout, "↻", "markRollout"),
    ]
    .into_iter()
    .filter(|(shown, ..)| *shown)
    .map(|(_, sign, word)| (sign, label(locale, word)))
    .unzip();
    (!signs.is_empty()).then(|| RowMarks {
        signs: signs.join(" "),
        words: words.join(", "),
    })
}

/// The number of the checker move a decision belongs to.
fn move_number(review: &ReviewDecision, games: &[MatchGame]) -> i32 {
    // A cube action after the last checker move belongs to the one that never came.
    review
        .decision
        .checker_no
        .or(review.next_checker_no)
        .or_else(|| {
            let game = games.iter().find(|game| game.game_no == review.game_no)?;
            game.position_count.checked_add(1)
        })
        .unwrap_or(review.decision.decision_no)
}

fn place(
    locale: Locale,
    game_no: i32,
    move_no: i32,
    player: i32,
    players: &[SharedString; 2],
) -> String {
    I18n::format(
        locale,
        "candidate",
        "mistakePlace",
        &[
            ("game", game_no.into()),
            ("move", move_no.into()),
            ("player", players[usize::from(player != 0)].as_ref().into()),
        ],
    )
}

impl Mistake {
    pub(super) fn from_review(review: ReviewDecision, games: &[MatchGame]) -> Option<Self> {
        let decision = &review.decision;
        let severity = state::parse_severity(&decision.severity)
            .filter(|severity| *severity != MoveSeverity::None)?;
        let target = match decision.kind.as_str() {
            "checker" => AnalysisTarget::Checker(review.position_uuid?),
            "cube" => AnalysisTarget::ReviewDecision(decision.decision_no),
            _ => return None,
        };
        let move_no = move_number(&review, games);
        Some(Self {
            severity,
            move_no,
            target,
            review,
        })
    }

    fn kind(&self) -> MistakeKind {
        match self.target {
            AnalysisTarget::Checker(_) => MistakeKind::Checker,
            _ => MistakeKind::Cube,
        }
    }

    fn navigation(&self, origin: Origin) -> GameNavigation {
        GameNavigation {
            game_no: self.review.game_no,
            target: Some(self.target),
            origin,
        }
    }

    pub(super) fn is_shown(&self, ws: &AnalysisWorkspace) -> bool {
        match self.target {
            AnalysisTarget::Checker(id) => ws.selected_checker_decision() == Some(id),
            _ => ws
                .active_cube_decision()
                .is_some_and(|row| row.id == self.review.id),
        }
    }
}

impl AnalysisWorkspace {
    pub(super) fn load_mistakes(
        &mut self,
        match_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let analysis_id = self.catalog_selected_id.clone();
        let analysis_check = analysis_id.clone();
        // The same analysis can have got further. Its list stays until it was read again.
        if self.mistakes.rows.is_empty() || self.mistakes.analysis_id != analysis_id {
            self.mistakes.coverage = MistakeCoverage::Loading;
            self.mistakes.rows.clear();
        }
        self.mistakes.analysis_id.clone_from(&analysis_id);
        let read = TokioBridge::read(cx, move || async move {
            let statistics = facade.get_match_statistics(
                match_id,
                CatalogStatisticsQuery {
                    analysis_id: analysis_id.clone(),
                    game_no: None,
                },
            );
            let reviews = async {
                let mut reviews = Vec::new();
                let mut after = None;
                loop {
                    let page = facade
                        .list_review_decisions(
                            match_id,
                            ReviewQuery {
                                analysis_id: analysis_id.clone(),
                                game_no: None,
                                player: None,
                                kind: None,
                                severity: None,
                                errors_only: true,
                                limit: Some(100),
                                after,
                                page: None,
                            },
                        )
                        .await?;
                    reviews.extend(page.items);
                    after = page.next_cursor;
                    if after.is_none() {
                        return Ok::<_, neondojo::domain_error::DomainError>(reviews);
                    }
                }
            };
            let (reviews, statistics) = tokio::join!(reviews, statistics);
            Ok::<_, neondojo::domain_error::DomainError>((reviews?, statistics.ok()))
        });
        self.mistakes_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.match_id != Some(match_id) || ws.catalog_selected_id != analysis_check {
                    return;
                }
                if let Ok(Ok((reviews, statistics))) = result {
                    ws.show_mistakes(reviews);
                    ws.mistakes.coverage = ws.mistake_coverage(statistics.as_ref());
                } else if ws.mistakes.rows.is_empty() {
                    ws.mistakes.coverage = MistakeCoverage::Failed;
                }
                ws.open_start(window, cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn show_mistakes(&mut self, reviews: Vec<ReviewDecision>) {
        let mut rows: Vec<_> = reviews
            .into_iter()
            .filter_map(|review| Mistake::from_review(review, &self.games).map(Rc::new))
            .collect();
        // A skipped double comes before the play it shares its number with.
        rows.sort_by_key(|row| {
            (
                row.review.game_no,
                row.review.decision.decision_no,
                row.kind() == MistakeKind::Checker,
            )
        });
        self.mistakes.rows = rows;
    }

    /// Opens a match without a requested decision at its costliest mistake, or at its
    /// first play when no mistake is known.
    pub(super) fn open_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.start_pending
            || self.catalog_loading
            || self.mistakes.coverage == MistakeCoverage::Loading
        {
            return;
        }
        let costliest = self.mistakes.rows.iter().reduce(|best, row| {
            if row.review.decision.equity_loss > best.review.decision.equity_loss {
                row
            } else {
                best
            }
        });
        if let Some(start) = costliest.map(|row| row.navigation(Origin::Start)) {
            self.navigate(start, window, cx);
        } else if let Some(game) = self.games.first() {
            self.select_game(game.game_no, None, window, cx);
        }
    }

    /// How much of the match the loaded mistakes cover, from the statistics of the same
    /// analysis. Without them the mistakes that were found are shown as incomplete.
    pub(super) fn mistake_coverage(
        &self,
        statistics: Option<&MatchAnalysisStatistics>,
    ) -> MistakeCoverage {
        let Some(statistics) = statistics else {
            return if self.mistakes.rows.is_empty() {
                MistakeCoverage::Failed
            } else {
                MistakeCoverage::Partial
            };
        };
        if let Some(summary) = &statistics.summary
            && summary
                .players
                .iter()
                .any(|side| side.checker_decisions + side.cube_decisions > 0)
        {
            // An analysis of one game only counts that game.
            return if cube_stats::is_partial_coverage(summary)
                || (summary.completed_games as usize) < self.games.len()
            {
                MistakeCoverage::Partial
            } else {
                MistakeCoverage::Complete
            };
        }
        // An analysis of one position has no match statistics.
        let one_position = self
            .catalog_selected
            .as_ref()
            .is_some_and(|entry| entry.position_id.is_some() && entry.status == "completed");
        match self.match_summary.as_ref().map(|m| m.position_count) {
            Some(1) if one_position => MistakeCoverage::Complete,
            _ if one_position => MistakeCoverage::Partial,
            _ => MistakeCoverage::NotAnalyzed,
        }
    }

    /// The left pane lists every move of the game. A saved position without its match
    /// has nothing else to list.
    pub(super) fn shows_all_moves(&self) -> bool {
        self.mistakes.all_moves
            || self
                .match_summary
                .as_ref()
                .is_some_and(|m| !m.source_available)
    }

    /// The mistakes in the order the list shows them. Next to every move of a game they
    /// follow the order of play.
    pub(super) fn listed_mistakes(&self) -> Vec<Rc<Mistake>> {
        let all_moves = self.shows_all_moves();
        let narrowing = self.mistakes.narrowing.filter(|_| !all_moves);
        let mut rows: Vec<_> = self
            .mistakes
            .rows
            .iter()
            .filter(|row| {
                self.move_player_filter
                    .is_none_or(|player| player == row.review.decision.player)
                    && narrowing.is_none_or(|narrowing| {
                        narrowing.severity == row.severity
                            && narrowing.kind.is_none_or(|kind| kind == row.kind())
                    })
            })
            .cloned()
            .collect();
        if self.mistakes.order == MistakeOrder::Cost && !all_moves {
            // Equal costs keep the order of play.
            rows.sort_by(|a, b| {
                let cost = |row: &Mistake| row.review.decision.equity_loss;
                cost(b).total_cmp(&cost(a))
            });
        }
        rows
    }

    pub(super) fn open_mistake(
        &mut self,
        row: &Mistake,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate(row.navigation(Origin::Mistake), window, cx);
    }

    pub(super) fn step_mistake(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.listed_mistakes();
        if rows.is_empty() {
            return;
        }
        // While E is held down the steps count on from the mistake that is being read.
        // It is still shown before the latest one, so the screen follows along.
        let reading = self
            .game_navigation
            .filter(|nav| self.loading_game && nav.origin == Origin::Mistake);
        let current = match self.queued_navigation.or(reading) {
            Some(nav) => rows
                .iter()
                .position(|row| row.navigation(Origin::Mistake) == nav),
            None => rows.iter().position(|row| row.is_shown(self)),
        };
        let last = rows.len() - 1;
        let index = match (current, forward) {
            (Some(index), true) if index < last => index + 1,
            (Some(_), true) => 0,
            (Some(0), false) => last,
            (Some(index), false) => index - 1,
            (None, _) => self.mistake_beside_shown(&rows, forward),
        };
        let next = rows[index].navigation(Origin::Mistake);
        if reading.is_some() {
            self.queued_navigation = Some(next);
        } else {
            self.navigate(next, window, cx);
        }
    }

    /// Where stepping starts from a decision that is not in the list: at the costliest
    /// mistake, or in the order of play at the next one.
    fn mistake_beside_shown(&self, rows: &[Rc<Mistake>], forward: bool) -> usize {
        let last = rows.len() - 1;
        let shown = self
            .place_shown()
            .filter(|_| self.mistakes.order == MistakeOrder::Play || self.shows_all_moves());
        let Some(shown) = shown else {
            return if forward { 0 } else { last };
        };
        // Within another game the game alone decides.
        let place = |row: &Mistake| {
            let index = (row.review.game_no == shown.0)
                .then(|| match row.target {
                    AnalysisTarget::Checker(id) => self.play_index(id),
                    _ => row.review.move_id.and_then(|id| self.move_index(id)),
                })
                .flatten()
                .unwrap_or_default();
            (
                row.review.game_no,
                index,
                row.kind() == MistakeKind::Checker,
            )
        };
        if forward {
            rows.iter()
                .position(|row| place(row) > shown)
                .unwrap_or_default()
        } else {
            rows.iter()
                .rposition(|row| place(row) < shown)
                .unwrap_or(last)
        }
    }

    /// Where the cube action on the board happened, named the way the list of mistakes
    /// does, and what was played.
    pub(super) fn cube_caption(
        &self,
        players: &[SharedString; 2],
        cx: &App,
    ) -> Option<(String, String)> {
        let locale = current_locale(cx);
        if let Some(review) = self.active_cube_decision() {
            let move_no = move_number(review, &self.games);
            let player = review.decision.player;
            return Some((
                place(locale, review.game_no, move_no, player, players),
                review.decision.played.clone(),
            ));
        }
        let mv = self.active_recorded_move()?;
        // It has the number of the checker move that follows it.
        let before = opening::linked_play(&self.source_moves, mv.id);
        let move_no = self
            .positions
            .iter()
            .find(|pos| Some(pos.id) == before)
            .map_or(1, |pos| pos.ply + 1);
        Some((
            place(locale, mv.game_no, move_no, mv.player, players),
            mv.notation.clone(),
        ))
    }

    /// Game, move and whether the play itself is shown rather than the double before it.
    fn place_shown(&self) -> Option<(i32, usize, bool)> {
        let game_no = self.current_game_no?;
        let (index, play) = match self.active_target.as_ref()? {
            ActiveBoardTarget::Checker { position_id } => (self.play_index(*position_id)?, true),
            ActiveBoardTarget::Cube { .. } => {
                let move_id = self.active_cube_decision()?.move_id?;
                (self.move_index(move_id)?, false)
            }
            ActiveBoardTarget::RecordedCube { move_id, .. } => (self.move_index(*move_id)?, false),
        };
        Some((game_no, index, play))
    }

    fn move_index(&self, move_id: Uuid) -> Option<usize> {
        self.source_moves.iter().position(|mv| mv.id == move_id)
    }

    fn play_index(&self, position_id: Uuid) -> Option<usize> {
        self.source_moves
            .iter()
            .position(|mv| mv.position_uuid == Some(position_id))
            .or_else(|| self.positions.iter().position(|pos| pos.id == position_id))
    }

    /// Limits the list to the mistakes a number in Statistics counts. The same number
    /// again shows all of them.
    pub(super) fn narrow_mistakes(
        &mut self,
        player: i32,
        narrowing: Narrowing,
        cx: &mut Context<Self>,
    ) {
        if self.mistakes.narrowing == Some(narrowing) && self.move_player_filter == Some(player) {
            self.mistakes.narrowing = None;
        } else {
            self.mistakes.narrowing = Some(narrowing);
            self.move_player_filter = Some(player);
        }
        self.mistakes.all_moves = false;
        cx.notify();
    }

    // ── Notes, bookmarks, cards and rollouts ─────────────────────────────────

    pub(super) fn load_marks(&mut self, cx: &mut Context<Self>) {
        let (Some(match_id), Some(facade)) = (
            self.match_id,
            cx.try_global::<DesktopAppContext>()
                .and_then(|ctx| ctx.facade()),
        ) else {
            return;
        };
        let epoch = self.match_epoch;
        let games: Vec<_> = self.games.iter().map(|game| game.game_no).collect();
        let read = TokioBridge::read(cx, move || async move {
            let mut marks = HashMap::new();
            for game_no in games {
                marks.extend(facade.history_marks(match_id, game_no).await?);
            }
            Ok::<_, neondojo::domain_error::DomainError>(marks)
        });
        self.mistakes.marks_task = Some(cx.spawn(async move |this, cx| {
            if let Ok(Ok(marks)) = read.await {
                let _ = this.update(cx, |ws, cx| {
                    if ws.match_epoch == epoch {
                        ws.mistakes.marks = Rc::new(marks);
                        cx.notify();
                    }
                });
            }
        }));
    }

    pub(super) fn marks(&self) -> Rc<HashMap<Uuid, HistoryMarks>> {
        self.mistakes.marks.clone()
    }

    // ── The left pane ────────────────────────────────────────────────────────

    /// What went wrong in the match, or every move of one game.
    pub(super) fn left_pane(
        &mut self,
        players: [SharedString; 2],
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let locale = current_locale(cx);
        let all_moves = self.shows_all_moves();
        let rows = self.listed_mistakes();
        let shown = rows.iter().position(|row| row.is_shown(self));
        let title: SharedString = match self.current_game_no {
            Some(game) if all_moves => I18n::format(
                locale,
                "candidate",
                "allMovesOfGame",
                &[("game", game.into())],
            )
            .into(),
            _ => label(locale, "whatWentWrong").into(),
        };
        let row = || {
            div()
                .px(px(6.0))
                .py(px(3.0))
                .border_b_1()
                .border_color(p.border)
        };
        let player_bar = ChoiceGroup::new("analysis-move-player-filter-bar")
            .small()
            .selected_index(Some(
                self.move_player_filter
                    .map_or(0, |player| usize::from(player != 0) + 1),
            ))
            .children([
                SharedString::from(label(locale, "bothPlayers")),
                players[0].clone(),
                players[1].clone(),
            ])
            .on_change(cx.listener(|ws, &index: &usize, _, cx| {
                ws.move_player_filter = index.checked_sub(1).map(|side| side as i32);
                cx.notify();
            }));
        let second_bar = if all_moves {
            self.render_game_selector(window, cx).into_any_element()
        } else {
            self.order_bar(locale, cx).into_any_element()
        };
        let body = if all_moves {
            self.move_history(players, cx).into_any_element()
        } else if rows.is_empty() {
            self.no_mistakes(locale, p, cx)
        } else {
            self.mistake_rows(rows.clone(), shown, players, p, cx)
        };
        let source_available = self
            .match_summary
            .as_ref()
            .is_none_or(|m| m.source_available);

        div()
            .id("analysis-move-history-pane")
            .test_support()
            .v_flex()
            .w(px(MOVE_LIST_PANE_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(p.surface)
            .border_r_1()
            .border_color(p.border)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .px(px(10.0))
                    .py(px(7.0))
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .id("analysis-list-title")
                            .test_support()
                            .aria_label(title.clone())
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(title),
                    )
                    .when(!all_moves && !rows.is_empty(), |el| {
                        el.child(self.mistake_count(locale, shown, rows.len(), p))
                    })
                    .when(
                        all_moves && self.current_game().is_some_and(|game| game.crawford),
                        |el| {
                            el.child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(p.warning_bg)
                                    .text_micro()
                                    .text_color(p.warning_text)
                                    .child(I18n::t(locale, "review-statistics", "crawford")),
                            )
                        },
                    ),
            )
            .child(row().child(player_bar))
            .child(row().child(second_bar))
            .children(
                self.mistakes
                    .narrowing
                    .filter(|_| !all_moves)
                    .map(|narrowing| row().child(narrowing_label(narrowing, locale, p, cx))),
            )
            .child(body)
            .children(
                self.current_game_no
                    .filter(|_| source_available)
                    .map(|game| {
                        div()
                            .v_flex()
                            .p(px(6.0))
                            .border_t_1()
                            .border_color(p.border)
                            .child(
                                ActionButton::new("analysis-all-moves")
                                    .label(if all_moves {
                                        label(locale, "mistakesOnly").to_owned()
                                    } else {
                                        I18n::format(
                                            locale,
                                            "candidate",
                                            "allMovesOfGame",
                                            &[("game", game.into())],
                                        )
                                    })
                                    .palette(p)
                                    .on_click(cx.listener(move |ws, _, _, cx| {
                                        ws.mistakes.all_moves = !all_moves;
                                        ws.scroll_to_selected_move();
                                        cx.notify();
                                    })),
                            )
                    }),
            )
            .into_any_element()
    }

    fn order_bar(&self, locale: Locale, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        ChoiceGroup::new("analysis-mistake-order")
            .small()
            .selected_index(Some(match self.mistakes.order {
                MistakeOrder::Cost => 0,
                MistakeOrder::Play => 1,
            }))
            .children([
                Choice::new(label(locale, "byCost")),
                Choice::new(label(locale, "inOrder")),
            ])
            .on_change(cx.listener(|ws, &index: &usize, _, cx| {
                ws.mistakes.order = if index == 0 {
                    MistakeOrder::Cost
                } else {
                    MistakeOrder::Play
                };
                cx.notify();
            }))
    }

    fn mistake_count(
        &self,
        locale: Locale,
        shown: Option<usize>,
        total: usize,
        p: NeonPalette,
    ) -> gpui_kit::AnyElement {
        let mut count = match shown {
            Some(index) => I18n::format(
                locale,
                "candidate",
                "indexOfTotal",
                &[
                    ("index", Param::from(index as i64 + 1)),
                    ("total", Param::from(total as i64)),
                ],
            ),
            None => total.to_string(),
        };
        let partial = self.mistakes.coverage == MistakeCoverage::Partial;
        if partial {
            count.push_str(" · ");
            count.push_str(I18n::t(locale, "library", "partial"));
        }
        div()
            .id("analysis-mistake-count")
            .test_support()
            .aria_label(count.clone())
            .flex_shrink_0()
            .text_micro()
            .tabular_nums()
            .text_color(p.muted)
            .when(partial, |el| {
                el.tooltip(move |window, cx| {
                    Tooltip::new(label(locale, "partialHint")).build(window, cx)
                })
            })
            .child(count)
            .into_any_element()
    }

    /// Why the list is empty, with the way out.
    fn no_mistakes(
        &self,
        locale: Locale,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let filtered = !self.mistakes.rows.is_empty();
        let (reason, hint) = match self.mistakes.coverage {
            _ if filtered => (label(locale, "noMatchingMistakes"), None),
            MistakeCoverage::Loading => (I18n::t(locale, "workspace", "loading"), None),
            MistakeCoverage::Failed => (label(locale, "mistakesNotLoaded"), None),
            MistakeCoverage::NotAnalyzed => (
                I18n::t(locale, "review-statistics", "notAnalyzed"),
                Some(label(locale, "analyzeHint")),
            ),
            MistakeCoverage::Partial => (
                label(locale, "noMistakes"),
                Some(label(locale, "partialHint")),
            ),
            MistakeCoverage::Complete => (label(locale, "noMistakes"), None),
        };
        let action = match self.mistakes.coverage {
            _ if filtered => None,
            MistakeCoverage::Failed => Some(
                ActionButton::new("analysis-retry-mistakes")
                    .label(label(locale, "retryRead"))
                    .palette(p)
                    .on_click(cx.listener(|ws, _, window, cx| {
                        if let Some(match_id) = ws.match_id {
                            ws.load_mistakes(match_id, window, cx);
                            cx.notify();
                        }
                    })),
            ),
            MistakeCoverage::NotAnalyzed | MistakeCoverage::Partial => {
                let jobs = self.job_controller.read(cx);
                let ready = jobs.can_start_match(jobs.options.engine, jobs.options.plies)
                    && self
                        .match_id
                        .is_some_and(|id| jobs.active_jobs_for_match(id).is_empty());
                Some(
                    ActionButton::new("analysis-analyze-mistakes")
                        .label(I18n::t(locale, "analysis-catalog", "analyze"))
                        .icon(ActionIconName::Analysis)
                        .primary()
                        .disabled(!ready)
                        .palette(p)
                        .on_click(cx.listener(|ws, _, window, cx| {
                            ws.on_analyze_match(&AnalyzeMatch, window, cx)
                        })),
                )
            }
            MistakeCoverage::Loading | MistakeCoverage::Complete => None,
        };
        div()
            .id("analysis-no-mistakes")
            .test_support()
            .aria_label(reason)
            .v_flex()
            .items_start()
            .gap(px(8.0))
            .flex_1()
            .p(px(12.0))
            .text_label()
            .text_color(p.text)
            .child(reason)
            .children(hint.map(|hint| div().text_meta().text_color(p.muted).child(hint)))
            .children(action)
            .into_any_element()
    }

    fn mistake_rows(
        &mut self,
        rows: Vec<Rc<Mistake>>,
        shown: Option<usize>,
        players: [SharedString; 2],
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        // Follow the decision on screen, but leave the list where the user scrolled it.
        let place = shown.map(|index| (index, rows.len()));
        if self.mistakes.scrolled_to != place
            && let Some((index, _)) = place
        {
            self.mistakes
                .scroll
                .scroll_to_item(index, gpui_kit::ScrollStrategy::Nearest);
        }
        self.mistakes.scrolled_to = place;

        let testing = self.session.testing;
        let workspace = cx.weak_entity();
        let marks = self.marks();
        let scroll = self.mistakes.scroll.clone();
        gpui_kit::uniform_list("analysis-mistakes", rows.len(), move |range, _, cx| {
            let locale = current_locale(cx);
            range
                .filter_map(|index| rows.get(index).map(|row| (index, row)))
                .map(|(index, row)| {
                    mistake_row(
                        row,
                        Some(index) == shown,
                        // The reply next to a double would give the double away.
                        testing && (Some(index) == shown || row.kind() == MistakeKind::Cube),
                        &players,
                        &marks,
                        workspace.clone(),
                        locale,
                        p,
                    )
                })
                .collect()
        })
        .flex_1()
        .h_full()
        .px(px(6.0))
        .py(px(4.0))
        .track_scroll(&scroll)
        .into_any_element()
    }
}

fn narrowing_label(
    narrowing: Narrowing,
    locale: Locale,
    p: NeonPalette,
    cx: &mut Context<AnalysisWorkspace>,
) -> impl IntoElement + use<> {
    let grade = SeverityStyle::resolve(narrowing.severity, &p).label(locale);
    let text = match narrowing.kind {
        Some(MistakeKind::Checker) => {
            format!(
                "{} · {grade}",
                I18n::t(locale, "review-statistics", "checker")
            )
        }
        Some(MistakeKind::Cube) => {
            format!("{} · {grade}", I18n::t(locale, "review-statistics", "cube"))
        }
        None => grade.to_owned(),
    };
    ActionButton::new("analysis-narrowing")
        .label(text)
        .icon(ActionIconName::Close)
        .active(true)
        .tooltip(label(locale, "showAllMistakes"))
        .palette(p)
        .on_click(cx.listener(|ws, _, _, cx| {
            ws.mistakes.narrowing = None;
            cx.notify();
        }))
}

fn mistake_row(
    row: &Rc<Mistake>,
    shown: bool,
    // A test asks for this decision.
    hidden: bool,
    players: &[SharedString; 2],
    marks: &HashMap<Uuid, HistoryMarks>,
    workspace: gpui_kit::WeakEntity<AnalysisWorkspace>,
    locale: Locale,
    p: NeonPalette,
) -> gpui_kit::AnyElement {
    let decision = &row.review.decision;
    let style = SeverityStyle::resolve(row.severity, &p);
    let played = if hidden {
        "?".to_owned()
    } else {
        play_label(locale, &decision.played)
    };
    let place = place(
        locale,
        row.review.game_no,
        row.move_no,
        decision.player,
        players,
    );
    let marks = row
        .review
        .position_uuid
        .or(row.review.move_id)
        .and_then(|id| marks.get(&id))
        .and_then(|marks| mark_texts(locale, marks));
    let mut name = format!(
        "{played} · {place} · {} {} · {} · {} EMG",
        label(locale, "best"),
        if decision.best.is_empty() {
            "—".to_owned()
        } else {
            play_label(locale, &decision.best)
        },
        style.label(locale),
        format_decimal(locale, -decision.equity_loss, 3, 6),
    );
    if hidden {
        name = format!("{played} · {place}");
    }
    if let Some(marks) = &marks {
        name.push_str(" · ");
        name.push_str(&marks.words);
    }
    let help = name.clone();
    let target = row.clone();
    let hover = if shown {
        p.selected_row_bg()
    } else {
        p.surface_alt.into()
    };
    div()
        .w_full()
        .h(px(ROW_HEIGHT))
        .py(px(1.0))
        .child(
            gpui_kit::base::Button::new(SharedString::from(format!("mistake-{}", row.review.id)))
                .aria_selected(shown)
                .accessibility_label(name)
                .v_flex()
                .justify_center()
                .gap(px(1.0))
                .size_full()
                .px(px(10.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(if shown { p.accent } else { p.border })
                .bg(if shown {
                    p.selected_row_bg()
                } else {
                    p.surface.into()
                })
                .cursor_pointer()
                .hover(move |el| el.bg(hover))
                .focus_visible(move |el| el.border_2().border_color(p.accent))
                .tooltip(move |window, cx| Tooltip::new(help.clone()).build(window, cx))
                .on_click(move |_, window, cx| {
                    let _ = workspace.update(cx, |ws, cx| {
                        // Shortcuts keep working when this row scrolls out of view.
                        ws.focus_handle.focus(window, cx);
                        ws.open_mistake(&target, window, cx);
                    });
                })
                .child(
                    div()
                        .h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .text_table()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(p.text)
                                .child(played),
                        )
                        .children((!hidden).then(|| {
                            div()
                                .flex_shrink_0()
                                .tabular_nums()
                                .text_color(style.fg)
                                .child(format!(
                                    "-{}",
                                    format_decimal(locale, decision.equity_loss, 3, 3)
                                ))
                        })),
                )
                .child(
                    div()
                        .h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .text_meta()
                        .text_color(p.muted)
                        .child(div().flex_1().min_w_0().truncate().child(place))
                        .children(marks.map(|marks| div().flex_shrink_0().child(marks.signs))),
                ),
        )
        .into_any_element()
}
