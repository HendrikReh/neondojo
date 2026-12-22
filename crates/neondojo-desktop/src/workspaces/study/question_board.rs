//! How Study shows a question, on the board or as its original Anki face, and
//! what the user answers to it.

use super::common::{CheckerExerciseController, position_to_board_position, preview_for_notation};
use super::fsrs_review::review_best;
use crate::anki_webview::{AnkiCardFaceRequest, AnkiCardFaceView, AnkiCardSide};
use gpui_kit::{App, Entity};
use neondojo::learning::{CardAnswer, CardQuestion};
use neondojo::model::Position;
use neondojo::practice::evaluation::{CubeOfferAction, CubeResponseAction, PracticeAnswer};
use neondojo::recurring_mistakes::MistakePracticeQuestion;
use neondojo_board::{BoardView, BoardViewMode};
use uuid::Uuid;

/// The answer entered so far for a question of `kind`, if it is complete.
pub(super) fn pending_answer(
    kind: &str,
    checker: Option<&CheckerExerciseController>,
    offer: Option<CubeOfferAction>,
    response: Option<CubeResponseAction>,
) -> Option<PracticeAnswer> {
    match kind {
        "checker" => checker
            .filter(|c| c.is_complete())
            .map(|c| PracticeAnswer::Checker {
                steps: c.play_steps(),
            }),
        "cube_offer" => offer.map(|action| PracticeAnswer::CubeOffer { action }),
        "cube_response" => response.map(|action| PracticeAnswer::CubeResponse { action }),
        _ => None,
    }
}

/// An original Anki card and the side to show.
#[derive(Clone, Copy)]
pub(super) struct AnkiFace {
    pub card_id: Uuid,
    pub answered: bool,
    pub visible: bool,
}

/// Shows `face` in the web view, or empties the view for a question on the board.
pub(super) fn show_anki_face(
    view: &Entity<AnkiCardFaceView>,
    face: Option<AnkiFace>,
    cx: &mut App,
) {
    view.update(cx, |view, cx| {
        if let Some(face) = face {
            view.set_visible(face.visible, cx);
        }
        let request = face.map(|face| {
            let side = if face.answered {
                AnkiCardSide::Back
            } else {
                AnkiCardSide::Front
            };
            AnkiCardFaceRequest::new(face.card_id, side)
        });
        view.set_request(request, cx);
    });
}

/// A question on the board.
pub(super) struct QuestionBoard<'a> {
    pub kind: &'a str,
    pub position: &'a Position,
    pub players: &'a [String; 2],
    /// The turn being entered for a checker question that is still open.
    pub entry: Option<&'a CheckerExerciseController>,
    /// The play to show for a checker question once it is answered.
    pub play: Option<&'a str>,
    /// How to show `play`.
    pub mode: BoardViewMode,
}

impl<'a> QuestionBoard<'a> {
    /// The card's position without a play, or `None` for a card without a position.
    pub fn card(card: &'a CardQuestion) -> Option<Self> {
        Some(Self::new(
            &card.kind,
            card.position.as_ref()?,
            &card.players,
        ))
    }

    pub fn mistake(question: &'a MistakePracticeQuestion) -> Self {
        Self::new(&question.kind, &question.position, &question.players)
    }

    fn new(kind: &'a str, position: &'a Position, players: &'a [String; 2]) -> Self {
        Self {
            kind,
            position,
            players,
            entry: None,
            play: None,
            mode: BoardViewMode::Arrows,
        }
    }

    pub fn show(self, board: &Entity<BoardView>, cx: &mut App) {
        let checker = self.kind == "checker";
        let mut position = position_to_board_position(self.position);
        let interaction = self.entry.filter(|_| checker).map(|entry| {
            position.board = entry.current_board();
            position.dice = entry.displayed_dice();
            entry.interaction_state()
        });
        let preview = self
            .play
            .filter(|_| checker)
            .and_then(|play| preview_for_notation(self.position, play));
        let mode = if preview.is_some() {
            self.mode
        } else {
            BoardViewMode::Before
        };
        let [white, black] = self.players.clone();
        board.update(cx, |board, cx| {
            board.set_players(white, black, cx);
            board.set_cube_offer_pending(self.kind == "cube_response", cx);
            board.set_show_pip_counts(true, cx);
            board.set_position(position, cx);
            board.set_interaction(interaction, cx);
            board.set_preview(preview, mode, cx);
        });
    }
}

/// Shows `card` for browsing, with the best play once `answered`. The answer can
/// arrive later than that.
pub(super) fn show_card_preview(
    card: &CardQuestion,
    answer: Option<&CardAnswer>,
    answered: bool,
    board: &Entity<BoardView>,
    anki: &Entity<AnkiCardFaceView>,
    anki_visible: bool,
    cx: &mut App,
) {
    let face = (card.kind == "anki").then_some(AnkiFace {
        card_id: card.id,
        answered,
        visible: anki_visible,
    });
    show_anki_face(anki, face, cx);
    if face.is_some() {
        return;
    }
    if let Some(question) = QuestionBoard::card(card) {
        QuestionBoard {
            play: answer
                .filter(|_| answered)
                .and_then(|answer| review_best(answer, None)),
            ..question
        }
        .show(board, cx);
    }
}
