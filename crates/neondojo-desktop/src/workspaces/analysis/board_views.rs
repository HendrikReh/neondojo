//! What stands around the board: the decision in one sentence and the move the board shows.
use super::*;
use crate::keybindings::{ShowBestMove, ShowPlayedMove, ShowPosition};
use neondojo::cube_context::cube_context;
use neondojo_i18n::{I18n, Locale, localize_decision};

/// One of the three views below the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardShows {
    Position,
    Played,
    Best,
}

impl BoardShows {
    pub const ALL: [Self; 3] = [Self::Position, Self::Played, Self::Best];
}

/// The two lines above the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardHeading {
    /// Who decides what. It never tells what was played, unless nobody evaluated it.
    pub decision: String,
    /// Game, move and score.
    pub place: String,
    pub bookmarked: bool,
}

/// The score as the players say it, with the points both still need.
fn score(locale: Locale, match_id: &str, player: i32) -> Option<String> {
    let context = cube_context(match_id, player).ok()?;
    let Some(away) = context.away else {
        return Some(I18n::t(locale, "app", "common.moneyGame").into());
    };
    let [white, black] = context.scores;
    let mut score = format!("{white}–{black} ({}a/{}a)", away[0], away[1]);
    let special = if context.crawford {
        Some(I18n::t(locale, "review-statistics", "crawford"))
    } else if context.post_crawford {
        Some(I18n::t(locale, "cube-context", "postCrawford"))
    } else {
        None
    };
    if let Some(special) = special {
        score.push_str(" · ");
        score.push_str(special);
    }
    Some(score)
}

impl AnalysisWorkspace {
    /// Position ID and Match ID of the board.
    pub(super) fn board_ids(&self) -> Option<(&str, &str)> {
        if let Some(mv) = self.active_recorded_move() {
            return Some((&mv.position_id, &mv.gnubg_match_id));
        }
        self.active_cube_decision()
            .and_then(|review| review.review_position.as_ref())
            .or(self.shown_position())
            .map(|pos| (pos.position_id.as_str(), pos.gnubg_match_id.as_str()))
    }

    pub(super) fn board_heading(
        &self,
        players: &[SharedString; 2],
        cx: &App,
    ) -> Option<BoardHeading> {
        let locale = current_locale(cx);
        let name = |player: i32| players[usize::from(player != 0)].as_ref();
        let ids = self.board_ids();
        let text = |key, params: &[(&str, neondojo_i18n::Param)]| {
            I18n::format(locale, "board-review", key, params)
        };
        let (game, move_no, player, decision) = if let Some(review) = self.active_cube_decision() {
            let player = review.decision.player;
            let decision = if matches!(review.decision.played.as_str(), "take" | "drop" | "pass") {
                let offered = ids
                    .and_then(|(_, match_id)| cube_context(match_id, player).ok())
                    .map(|context| context.cube_value * 2);
                offered.map_or_else(
                    || name(player).to_owned(),
                    |cube| {
                        text(
                            "takeOrPass",
                            &[
                                ("opponent", name(1 - player).into()),
                                ("cube", cube.into()),
                                ("player", name(player).into()),
                            ],
                        )
                    },
                )
            } else {
                text("doubleOrRoll", &[("player", name(player).into())])
            };
            let move_no = mistakes::move_number(review, &self.games);
            (review.game_no, move_no, player, decision)
        } else if let Some(mv) = self.active_recorded_move() {
            // It has the number of the checker move that follows it.
            let before = opening::linked_play(&self.source_moves, mv.id);
            let move_no = self
                .positions
                .iter()
                .find(|pos| Some(pos.id) == before)
                .map_or(1, |pos| pos.ply + 1);
            // Without an evaluation nothing else on the screen says what was done.
            let action = localize_decision(locale, &mv.notation);
            let decision = format!("{} · {action}", name(mv.player));
            (mv.game_no, move_no, mv.player, decision)
        } else {
            let pos = self.shown_position()?;
            let dice: Vec<_> = pos.dice.iter().map(ToString::to_string).collect();
            let decision = text(
                "toPlay",
                &[
                    ("player", name(pos.player).into()),
                    ("dice", dice.join("–").as_str().into()),
                ],
            );
            (pos.game_no, pos.ply, pos.player, decision)
        };
        // A position that was set up by hand has no game around it.
        let recorded = !self
            .match_summary
            .as_ref()
            .is_some_and(|summary| summary.manual_position);
        let place = recorded.then(|| mistakes::game_and_move(locale, game, move_no));
        let score = ids.and_then(|(_, match_id)| score(locale, match_id, player));
        Some(BoardHeading {
            decision,
            place: place
                .into_iter()
                .chain(score)
                .collect::<Vec<_>>()
                .join(" · "),
            bookmarked: self.bookmarked && self.shown_position().is_some(),
        })
    }

    // ── Position, Played and Best ────────────────────────────────────────────

    /// The checker play whose moves the board can show. A test must not tell them.
    fn movable_play(&self) -> Option<&Position> {
        self.shown_position()
            .filter(|_| self.active_cube_decision().is_none() && !self.session.testing)
    }

    fn best_route(&self, cx: &App) -> Option<String> {
        let prepared = self.prepared(self.movable_play()?, current_locale(cx));
        Some(prepared.candidates[prepared.best()?].preview().to_owned())
    }

    /// The views the decision on the board has.
    pub(super) fn board_choices(&self, cx: &App) -> Vec<BoardShows> {
        let mut views = vec![BoardShows::Position];
        if self.movable_play().is_some() {
            views.push(BoardShows::Played);
        }
        if self.best_route(cx).is_some() {
            views.push(BoardShows::Best);
        }
        views
    }

    /// Which of the three views is on the board. None while another move or roll is.
    pub(super) fn board_shows(&self, cx: &App) -> Option<BoardShows> {
        let Some(pos) = self.movable_play() else {
            return Some(BoardShows::Position);
        };
        if self.preview.effective_mode() == BoardViewMode::Before {
            return Some(BoardShows::Position);
        }
        if self.preview.hypothetical_dice.is_some() {
            return None;
        }
        let Some(shown) = self.preview.effective_candidate() else {
            return Some(BoardShows::Played);
        };
        if shown.comparison.is_some() {
            return None;
        }
        let prepared = self.prepared(pos, current_locale(cx));
        match prepared.index_of(pos, &shown.route) {
            Some(index) if Some(index) == prepared.best() => Some(BoardShows::Best),
            Some(index) if Some(index) == prepared.played() => Some(BoardShows::Played),
            None if shown.route == pos.notation => Some(BoardShows::Played),
            _ => None,
        }
    }

    pub(super) fn show_on_board(&mut self, view: BoardShows, cx: &mut Context<Self>) {
        if self.movable_play().is_none() {
            return;
        }
        let best = self.best_route(cx);
        if view == BoardShows::Best && best.is_none() {
            return;
        }
        self.preview.reset();
        self.selected_dice_cell = None;
        // The next decision starts with the same view. The best move is a look at this one.
        match view {
            BoardShows::Position => self.preferred_mode = BoardViewMode::Before,
            BoardShows::Played => self.preferred_mode = BoardViewMode::Arrows,
            BoardShows::Best => {
                self.preview.candidate = best.map(CandidatePreview::move_only);
            }
        }
        if view != BoardShows::Position {
            self.preview.mode = BoardViewMode::Arrows;
        }
        self.sync_board(cx);
        cx.notify();
    }

    pub(super) fn on_show_position(
        &mut self,
        _: &ShowPosition,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_on_board(BoardShows::Position, cx);
    }

    pub(super) fn on_show_played_move(
        &mut self,
        _: &ShowPlayedMove,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_on_board(BoardShows::Played, cx);
    }

    pub(super) fn on_show_best_move(
        &mut self,
        _: &ShowBestMove,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_on_board(BoardShows::Best, cx);
    }

    /// Names the move on the board. The position itself needs no name.
    pub(super) fn board_caption(&self, cx: &App) -> Option<String> {
        let locale = current_locale(cx);
        if self.copied_feedback {
            return Some(format!(
                "{}: {}",
                I18n::t(locale, "app", "app.positionId"),
                I18n::t(locale, "library", "copied")
            ));
        }
        let pos = self.movable_play()?;
        let mode = self.preview.effective_mode();
        if mode == BoardViewMode::Before {
            return None;
        }
        let name = if let Some(roll) = &self.preview.hypothetical_dice {
            let [first, second] = roll.dice;
            let play = candidate_data::route_label(locale, &roll.best_notation);
            format!("{first}–{second}: {play}")
        } else if let Some(name) = self.shown_move_name(cx) {
            name
        } else {
            // A move of another engine names that engine.
            self.preview.effective_candidate().map_or_else(
                || candidate_data::route_label(locale, &pos.notation),
                |shown| shown.caption(locale),
            )
        };
        Some(if mode == BoardViewMode::After {
            format!("{name} · {}", I18n::t(locale, "board-review", "after"))
        } else {
            name
        })
    }
}
