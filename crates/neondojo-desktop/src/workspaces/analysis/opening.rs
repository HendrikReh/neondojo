//! Opens a decision only after everything it shows was read. Until then the previous
//! decision stays on screen, so the list, the board and the panel change together.

use super::*;
use neondojo::{
    domain_error::DomainError, facade::BackendFacade, model::Job,
    move_assessments::GameMoveAssessments, move_catalog::GameDecisions,
    position_rollouts::RolloutSummary,
};

/// Who asked for a decision, which determines the tab that shows it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    /// A game from the picker, a link or the restored selection.
    Open,
    /// The first decision of a match that was opened without one.
    Start,
    /// The list of mistakes. The tab follows the decision, except notes and cards.
    Mistake,
    /// The decision on screen, with evaluations that changed.
    Reload,
}

/// A decision that was asked for. The game on screen and the saved selection only
/// change once it was read, and a failed read can be repeated.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct GameNavigation {
    pub game_no: i32,
    pub target: Option<AnalysisTarget>,
    pub origin: Origin,
}

struct LoadedGame {
    positions: Vec<Position>,
    decisions: GameDecisions,
    assessments: Option<GameMoveAssessments>,
}

struct LoadedDecision {
    game: Option<LoadedGame>,
    cube: Option<ReviewDecision>,
    details: Option<LoadedDetails>,
}

/// What the panel and the board buttons show for one play.
#[derive(Clone, PartialEq)]
pub(super) struct DetailsRequest {
    pub position_id: Uuid,
    pub analysis_id: Option<String>,
    pub engine: MatchAnalysisEngine,
    pub book_revision: Option<OpeningBookSettingsRevision>,
}

pub(super) struct PositionDetails {
    pub bookmarked: bool,
    pub book: Option<BookLookup>,
    pub jobs: Result<Vec<Job>, DomainError>,
    pub rollouts: RolloutSummary,
}

pub(super) struct LoadedDetails {
    pub request: DetailsRequest,
    pub result: Result<Option<SelectedPositionAnalysis>, DomainError>,
    pub details: PositionDetails,
}

/// The play a cube action belongs to: the one before a double, take or pass. A skipped
/// double is recorded on its own play.
pub(super) fn linked_play(moves: &[StoredMove], move_id: Uuid) -> Option<Uuid> {
    let index = moves.iter().position(|mv| mv.id == move_id)?;
    moves[..=index].iter().rev().find_map(|mv| mv.position_uuid)
}

async fn read_game(
    facade: &BackendFacade,
    match_id: Uuid,
    game_no: i32,
    analysis_id: Option<String>,
) -> Result<LoadedGame, DomainError> {
    let positions = async {
        let mut positions = Vec::new();
        let mut after = None;
        loop {
            let page = facade
                .list_positions(PositionQuery {
                    database_id: None,
                    match_id: Some(match_id),
                    game_no: Some(game_no),
                    position_id: None,
                    after,
                    limit: Some(100),
                })
                .await?;
            positions.extend(page.items);
            after = page.next_cursor;
            if after.is_none() {
                return Ok::<_, DomainError>(positions);
            }
        }
    };
    let (positions, decisions, assessments) = tokio::join!(
        positions,
        facade.get_move_catalog(match_id, game_no),
        facade.get_move_assessments(
            match_id,
            MoveAssessmentQuery {
                game_no,
                analysis_id,
            },
        ),
    );
    Ok(LoadedGame {
        positions: positions?,
        decisions: decisions?,
        assessments: assessments.ok(),
    })
}

/// Finds one cube decision of a game, whatever the list on the Cube tab is limited to.
pub(super) async fn find_cube(
    facade: &BackendFacade,
    match_id: Uuid,
    game_no: Option<i32>,
    analysis_id: Option<String>,
    wanted: impl Fn(&ReviewDecision) -> bool,
) -> Result<Option<ReviewDecision>, DomainError> {
    let mut after = None;
    loop {
        let page = facade
            .list_review_decisions(
                match_id,
                ReviewQuery {
                    analysis_id: analysis_id.clone(),
                    game_no,
                    player: None,
                    kind: Some("cube".to_string()),
                    severity: None,
                    errors_only: false,
                    limit: Some(100),
                    after,
                    page: None,
                },
            )
            .await?;
        if let Some(row) = page.items.into_iter().find(&wanted) {
            return Ok(Some(row));
        }
        after = page.next_cursor;
        if after.is_none() {
            return Ok(None);
        }
    }
}

pub(super) async fn read_details(
    facade: &BackendFacade,
    position_id: Uuid,
    engine: MatchAnalysisEngine,
) -> PositionDetails {
    let (bookmark, book, jobs, rollouts) = tokio::join!(
        facade.get_position_bookmark(position_id),
        facade.lookup_opening_book_position(position_id),
        facade.list_position_jobs(position_id, Some(engine)),
        facade.rollout_summary(RolloutTargetQuery {
            position_id: Some(position_id),
            move_id: None,
            subject: Some(RolloutSubject::Checker),
        }),
    );
    PositionDetails {
        bookmarked: bookmark.is_ok_and(|bookmark| bookmark.saved),
        book: book.ok(),
        jobs,
        rollouts: rollouts.unwrap_or_default(),
    }
}

impl AnalysisWorkspace {
    pub(super) fn select_game(
        &mut self,
        game_no: i32,
        target: Option<AnalysisTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let navigation = GameNavigation {
            game_no,
            target,
            origin: Origin::Open,
        };
        self.navigate(navigation, window, cx);
    }

    /// Reads a decision and then shows it, instead of whatever was asked for before.
    pub(super) fn navigate(
        &mut self,
        navigation: GameNavigation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_navigation();
        if self.current_game_id.is_none() {
            // Nothing is on screen that could stay there.
            self.clear_game(navigation.game_no);
            self.sync_board(cx);
        }
        self.game_navigation = Some(navigation);
        self.read_navigation(window, cx);
        cx.notify();
    }

    /// Reads the decision on screen again after its evaluations changed.
    pub(super) fn reload_decision(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A decision that is being read replaces the one on screen anyway.
        if self.loading_game || (self.current_game_id.is_none() && self.game_navigation.is_some()) {
            return self.read_navigation(window, cx);
        }
        let Some(game_no) = self.current_game_no else {
            return;
        };
        let target = match &self.active_target {
            Some(ActiveBoardTarget::Checker { position_id }) => {
                Some(AnalysisTarget::Checker(*position_id))
            }
            Some(ActiveBoardTarget::Cube { decision_no, .. }) => {
                Some(AnalysisTarget::ReviewDecision(*decision_no))
            }
            Some(ActiveBoardTarget::RecordedCube { move_id, .. }) => {
                Some(AnalysisTarget::RecordedMove {
                    id: *move_id,
                    show_note: false,
                })
            }
            None => None,
        };
        let navigation = GameNavigation {
            game_no,
            target,
            origin: Origin::Reload,
        };
        self.navigate(navigation, window, cx);
    }

    pub(super) fn cancel_navigation(&mut self) {
        self.start_pending = false;
        self.game_navigation = None;
        self.queued_navigation = None;
        self.game_load_task = None;
        self.loading_game = false;
        self.game_error = None;
    }

    /// Empties everything that belongs to one game before another one is shown.
    fn clear_game(&mut self, game_no: i32) {
        // A Cube list limited to one game follows to the game that is opened.
        if self.current_game_no != Some(game_no) && self.cube_filter.game_no.is_some() {
            self.cube_filter.game_no = Some(game_no);
        }
        self.current_game_no = Some(game_no);
        self.game_epoch = self.game_epoch.wrapping_add(1);
        self.position_epoch = self.position_epoch.wrapping_add(1);
        self.position_load_task = None;
        self.assessment_load_task = None;
        self.comparison = Default::default();
        self.current_game_id = None;
        self.positions.clear();
        self.source_moves.clear();
        self.assessments.clear();
        self.history_cube_review.clear();
        self.active_target = None;
        self.position_error = None;
        self.position_result = None;
        self.position_result_loading = false;
        self.opening_book = None;
        self.opening_book_loading = false;
        self.compare_slots = Default::default();
        self.dice_state = DiceTabState::Idle;
        self.selected_dice_cell = None;
        self.observed_rolls = None;
        self.observed_rolls_error = None;
        self.bookmarked = false;
        self.catalog_task = None;
        self.catalog_epoch = self.catalog_epoch.wrapping_add(1);
        self.catalog_items.clear();
        self.catalog_next_cursor = None;
        self.catalog_loading = false;
        self.preview.reset();
    }

    pub(super) fn details_request(&self, position_id: Uuid, cx: &App) -> DetailsRequest {
        DetailsRequest {
            position_id,
            analysis_id: self.catalog_selected_id.clone(),
            engine: self.calculation_engine(cx),
            book_revision: cx.try_global::<OpeningBookSettingsRevision>().copied(),
        }
    }

    pub(super) fn read_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loading_game = false;
        let (Some(match_id), Some(navigation)) = (self.match_id, self.game_navigation) else {
            return;
        };
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            let failed = neondojo_i18n::I18n::t(current_locale(cx), "candidate", "loadFailed");
            self.game_error = Some(failed.into());
            return;
        };
        self.loading_game = true;
        self.game_error = None;
        let GameNavigation {
            game_no,
            target,
            origin,
        } = navigation;
        let other_game = self.current_game_no != Some(game_no) || self.current_game_id.is_none();
        let shown = (!other_game && origin != Origin::Reload)
            .then(|| (self.positions.to_vec(), self.source_moves.to_vec()));
        // The list of mistakes already holds the evaluation. A reload replaces it.
        let known_cube = match target {
            Some(AnalysisTarget::ReviewDecision(no)) if origin != Origin::Reload => {
                self.known_cube(game_no, no)
            }
            _ => None,
        };
        // The first read of a match does not know yet which analysis it displays.
        let details = self
            .catalog_initialized
            .then(|| self.details_request(Uuid::nil(), cx));
        let analysis_id = self.catalog_selected_id.clone();
        let (requested_analysis, requested_details) = (analysis_id.clone(), details.clone());
        let read = TokioBridge::read(cx, move || async move {
            let game = match &shown {
                Some(_) => None,
                None => Some(read_game(&facade, match_id, game_no, analysis_id.clone()).await?),
            };
            let (positions, moves) = match (&game, &shown) {
                (Some(game), _) => (&game.positions, &game.decisions.items),
                (None, Some((positions, moves))) => (positions, moves),
                (None, None) => unreachable!("either the game was read or it is on screen"),
            };
            let cube = match target {
                Some(AnalysisTarget::ReviewDecision(_)) if known_cube.is_some() => known_cube,
                Some(AnalysisTarget::ReviewDecision(no)) => {
                    find_cube(&facade, match_id, Some(game_no), analysis_id, |row| {
                        row.decision.decision_no == no
                    })
                    .await?
                }
                _ => None,
            };
            let play = match (target, &cube) {
                (Some(AnalysisTarget::ReviewDecision(_)), Some(cube)) => {
                    cube.move_id.and_then(|id| linked_play(moves, id))
                }
                (Some(AnalysisTarget::RecordedMove { id, .. }), _) => linked_play(moves, id),
                (Some(AnalysisTarget::Checker(id)), _)
                    if positions.iter().any(|position| position.id == id) =>
                {
                    Some(id)
                }
                _ => positions.first().map(|position| position.id),
            };
            let details = match (details, play) {
                (Some(request), Some(position_id)) => {
                    let request = DetailsRequest {
                        position_id,
                        ..request
                    };
                    let (result, details) = tokio::join!(
                        facade.get_position_analysis_result(
                            position_id,
                            request.analysis_id.as_deref()
                        ),
                        read_details(&facade, position_id, request.engine),
                    );
                    Some(LoadedDetails {
                        request,
                        result,
                        details,
                    })
                }
                _ => None,
            };
            Ok::<_, DomainError>(LoadedDecision {
                game,
                cube,
                details,
            })
        });
        self.game_load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.catalog_selected_id != requested_analysis
                    || requested_details
                        .is_some_and(|request| request != ws.details_request(Uuid::nil(), cx))
                {
                    // Another analysis or engine was chosen since the read began.
                    return ws.read_navigation(window, cx);
                }
                match result {
                    Ok(Ok(loaded)) => ws.show_decision(match_id, navigation, loaded, window, cx),
                    result => {
                        let locale = current_locale(cx);
                        ws.loading_game = false;
                        ws.queued_navigation = None;
                        ws.game_error = Some(match result {
                            Ok(Err(err)) => crate::i18n::format_domain_error(locale, &err),
                            _ => neondojo_i18n::I18n::t(locale, "candidate", "loadFailed").into(),
                        });
                        cx.notify();
                    }
                }
            });
        }));
    }

    /// The evaluation of a cube decision that a loaded list already holds.
    fn known_cube(&self, game_no: i32, decision_no: i32) -> Option<ReviewDecision> {
        self.mistakes
            .rows
            .iter()
            .map(|row| &row.review)
            .chain(self.cube_decisions.iter())
            .find(|row| {
                row.decision.kind == "cube"
                    && row.game_no == game_no
                    && row.decision.decision_no == decision_no
            })
            .cloned()
    }

    /// Replaces the decision on screen in one go.
    fn show_decision(
        &mut self,
        match_id: Uuid,
        navigation: GameNavigation,
        loaded: LoadedDecision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let GameNavigation {
            game_no,
            target,
            origin,
        } = navigation;
        let next = self.queued_navigation.take();
        self.cancel_navigation();

        let reread = loaded.game.is_some();
        if let Some(game) = loaded.game {
            let other_game =
                self.current_game_no != Some(game_no) || self.current_game_id.is_none();
            if other_game {
                self.clear_game(game_no);
            } else {
                self.game_epoch = self.game_epoch.wrapping_add(1);
                self.assessment_load_task = None;
                self.history_cube_review.clear();
            }
            *self.positions = game.positions;
            self.current_game_id = Some(game.decisions.game_id);
            *self.source_moves = game.decisions.items;
            self.show_assessments(game.assessments);
            if other_game && self.checker_subtab == CheckerSubTab::Observed {
                self.load_observed_rolls(match_id, cx);
            }
        }

        self.ready_details = loaded.details;
        match (target, loaded.cube) {
            (Some(AnalysisTarget::ReviewDecision(_)), Some(cube)) => {
                self.show_cube(match_id, origin, cube, window, cx);
            }
            (Some(AnalysisTarget::ReviewDecision(_)), None) => {
                self.show_missing_cube(origin, window, cx);
            }
            (Some(AnalysisTarget::RecordedMove { .. }), _) if origin == Origin::Reload => {
                self.refresh_recorded_review(false, window, cx);
                self.sync_board(cx);
            }
            (Some(AnalysisTarget::RecordedMove { id, show_note }), _) => {
                self.select_recorded_move(id, show_note, window, cx);
            }
            (Some(AnalysisTarget::Checker(id)), _)
                if self.positions.iter().any(|position| position.id == id) =>
            {
                if self.active_tab == AnalysisDetailTab::Cube && origin != Origin::Reload
                    || self.active_tab == AnalysisDetailTab::Statistics && origin == Origin::Mistake
                {
                    self.enter_tab(AnalysisDetailTab::Overview);
                }
                self.select_checker_position(id, window, cx);
            }
            _ => self.show_first_decision(window, cx),
        }
        // The play behind a cube decision stays selected, but its result can have changed.
        if origin == Origin::Reload
            && self.ready_details.is_some()
            && let Some(play) = self.active_checker_position_id()
        {
            self.load_position_details(play, window, cx);
        }
        self.ready_details = None;

        // A cube decision opened by its number loads the list itself.
        if reread
            && self.cube_filter.game_no.is_some()
            && !matches!(target, Some(AnalysisTarget::ReviewDecision(_)))
        {
            self.load_cube_decisions(match_id, window, cx);
        }
        if reread && self.active_checker_position_id().is_none() {
            self.refresh_catalog(match_id, None, window, cx);
            self.persist_workspace_selection(cx);
        }
        if self.active_tab == AnalysisDetailTab::Notes {
            self.load_current_note(window, cx);
        }
        cx.notify();
        if let Some(next) = next {
            self.navigate(next, window, cx);
        }
    }

    fn show_first_decision(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(play) = self.positions.first().map(|position| position.id) {
            return self.select_checker_position(play, window, cx);
        }
        // A game without checker plays (`position_count == 0`).
        let game_no = self.current_game_no;
        if let Some((id, no)) = self
            .cube_decisions
            .iter()
            .find(|row| Some(row.game_no) == game_no)
            .map(|row| (row.id.clone(), row.decision.decision_no))
        {
            self.select_cube_decision(id, no, None, window, cx);
        } else {
            self.set_board_target(None, window, cx);
            self.sync_board(cx);
        }
    }

    fn show_cube(
        &mut self,
        match_id: Uuid,
        origin: Origin,
        cube: ReviewDecision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let follow = match self.active_tab {
            _ if origin == Origin::Open => true,
            AnalysisDetailTab::Overview => origin != Origin::Reload,
            AnalysisDetailTab::Statistics => origin == Origin::Mistake,
            _ => false,
        };
        if follow {
            self.enter_tab(AnalysisDetailTab::Cube);
        }
        // The list on the Cube tab has to contain the decision that is open.
        let listed = self.cube_decisions.iter().any(|row| row.id == cube.id);
        if origin == Origin::Open || (!listed && !self.cube_loading) {
            if origin != Origin::Reload {
                self.cube_filter.reset();
                self.cube_filter.game_no = Some(cube.game_no);
            }
            self.load_cube_decisions(match_id, window, cx);
        }
        let play = cube
            .move_id
            .and_then(|id| linked_play(&self.source_moves, id));
        let (id, decision_no) = (cube.id.clone(), cube.decision.decision_no);
        if play.is_none() {
            // Without its own play it must not borrow the one shown before.
            self.active_target = None;
        }
        *self.history_cube_review = Some(cube);
        self.select_cube_decision(id, decision_no, play, window, cx);
    }

    /// The displayed analysis does not hold the cube decision that was asked for.
    fn show_missing_cube(&mut self, origin: Origin, window: &mut Window, cx: &mut Context<Self>) {
        if origin == Origin::Reload {
            self.history_cube_review.clear();
            self.sync_board(cx);
            return;
        }
        cx.emit(WorkspaceEvent::ShowNotice(make_notice(
            "cube-target-missing",
            BannerKind::Error,
            neondojo_i18n::I18n::t(current_locale(cx), "app", "error.positionMissing"),
        )));
        if self.active_target.is_none() {
            self.show_first_decision(window, cx);
        }
    }

    /// Shows a tab whose content the opened decision brings along.
    pub(super) fn enter_tab(&mut self, tab: AnalysisDetailTab) {
        if self.active_tab == AnalysisDetailTab::Cube && tab != AnalysisDetailTab::Cube {
            self.cube_auto_select.on_leave_cube_tab();
        }
        if self.active_tab != AnalysisDetailTab::Cube && tab == AnalysisDetailTab::Cube {
            self.cube_auto_select.on_enter_cube_tab();
        }
        self.active_tab = tab;
    }
}
