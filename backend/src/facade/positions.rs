//! Saved positions browser, bookmarks, saved filters, decision search,
//! deck additions, and similar-positions practice facade methods.

use super::{BackendFacade, FacadeFuture};
use crate::{
    learning::{self, AddDecisions, AddDecisionsResult, AddPositions, AddPositionsResult},
    model::Position,
    position_bookmarks::{self, PositionBookmark},
    position_browser::{
        self, CreateDecisionSearch, CreatePositionFilter, DecisionFilterDefinition,
        PositionAnalysisReadiness, PositionBrowserPage, PositionFilterDefinition,
        SavedDecisionSearch, SavedPositionFilter, UpdateDecisionSearch, UpdatePositionFilter,
    },
    position_editor::{self, PositionSetup},
    recurring_mistakes::{self, DecisionSearchPage, DecisionSearchQuery},
    similar_positions::{
        self, CheckerPracticeAnswer, CheckerPracticeMove, CheckerPracticeScore,
        SaveSimilarPracticeSummary, SimilarPositions, SimilarPracticeHistory,
        SimilarPracticeSummary, SimilarQuery,
    },
};
use uuid::Uuid;

impl BackendFacade {
    pub fn position_setup(&self, id: Uuid) -> FacadeFuture<'_, PositionSetup> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            crate::play::require_position_review_available_in(&self.state, id).await?;
            position_editor::load(self.state.library(), id).await
        })
    }

    pub fn save_manual_position(
        &self,
        name: String,
        setup: PositionSetup,
    ) -> FacadeFuture<'_, Position> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_editor::save(self.state.library(), name, setup).await
        })
    }

    // ── Saved Positions & Bookmarks ──────────────────────────────────────────

    pub fn search_saved_positions(
        &self,
        filters: PositionFilterDefinition,
        after: Option<String>,
        page: Option<i64>,
        limit: Option<i64>,
    ) -> FacadeFuture<'_, PositionBrowserPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::search_saved_positions(&self.state, filters, after, page, limit).await
        })
    }

    pub fn position_analysis_readiness(
        &self,
        position_ids: Vec<Uuid>,
    ) -> FacadeFuture<'_, PositionAnalysisReadiness> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::check_analysis_readiness(&self.state, AddPositions { position_ids })
                .await
        })
    }

    pub fn get_position_bookmark(&self, position_id: Uuid) -> FacadeFuture<'_, PositionBookmark> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_bookmarks::read_bookmark(&self.state, position_id).await
        })
    }

    pub fn bookmark_position(&self, position_id: Uuid) -> FacadeFuture<'_, PositionBookmark> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_bookmarks::create_bookmark(&self.state, position_id).await
        })
    }

    pub fn unbookmark_position(&self, position_id: Uuid) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_bookmarks::delete_bookmark(&self.state, position_id).await
        })
    }

    pub fn batch_remove_bookmarks(&self, position_ids: Vec<Uuid>) -> FacadeFuture<'_, u64> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_bookmarks::batch_delete_bookmarks(&self.state, position_ids).await
        })
    }

    // ── Saved Position Filters / Searches ────────────────────────────────────

    pub fn list_saved_searches(&self) -> FacadeFuture<'_, Vec<SavedPositionFilter>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::list_saved_filters(&self.state).await
        })
    }

    pub fn save_position_search(
        &self,
        input: CreatePositionFilter,
    ) -> FacadeFuture<'_, SavedPositionFilter> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::create_saved_filter(&self.state, input).await
        })
    }

    pub fn update_saved_search(
        &self,
        id: Uuid,
        input: UpdatePositionFilter,
    ) -> FacadeFuture<'_, SavedPositionFilter> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::update_saved_filter(&self.state, id, input).await
        })
    }

    pub fn delete_saved_search(&self, id: Uuid, expected_version: i64) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::delete_saved_filter::<PositionFilterDefinition>(
                &self.state,
                id,
                expected_version,
            )
            .await
        })
    }

    // ── Saved Decision Searches ──────────────────────────────────────────────

    pub fn list_saved_decision_searches(&self) -> FacadeFuture<'_, Vec<SavedDecisionSearch>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::list_saved_filters(&self.state).await
        })
    }

    pub fn save_decision_search(
        &self,
        input: CreateDecisionSearch,
    ) -> FacadeFuture<'_, SavedDecisionSearch> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::create_saved_filter(&self.state, input).await
        })
    }

    pub fn update_saved_decision_search(
        &self,
        id: Uuid,
        input: UpdateDecisionSearch,
    ) -> FacadeFuture<'_, SavedDecisionSearch> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::update_saved_filter(&self.state, id, input).await
        })
    }

    pub fn delete_saved_decision_search(
        &self,
        id: Uuid,
        expected_version: i64,
    ) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::delete_saved_filter::<DecisionFilterDefinition>(
                &self.state,
                id,
                expected_version,
            )
            .await
        })
    }

    // ── Decisions Search & Deck Additions ────────────────────────────────────

    pub fn add_positions_to_deck(
        &self,
        deck_id: Uuid,
        position_ids: Vec<Uuid>,
    ) -> FacadeFuture<'_, AddPositionsResult> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::add_positions_to_deck_service(
                &self.state,
                deck_id,
                AddPositions { position_ids },
            )
            .await
        })
    }

    pub fn search_decisions(
        &self,
        query: DecisionSearchQuery,
    ) -> FacadeFuture<'_, DecisionSearchPage> {
        self.search_decisions_sorted(query, recurring_mistakes::DecisionSearchSort::Loss)
    }

    pub fn search_decisions_sorted(
        &self,
        query: DecisionSearchQuery,
        sort: recurring_mistakes::DecisionSearchSort,
    ) -> FacadeFuture<'_, DecisionSearchPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            recurring_mistakes::search_decisions_sorted_service(&self.state, query, sort).await
        })
    }

    pub fn add_decisions_to_deck(
        &self,
        deck_id: Uuid,
        decisions: Vec<recurring_mistakes::MistakeReference>,
    ) -> FacadeFuture<'_, AddDecisionsResult> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::add_decisions_to_deck_service(
                &self.state,
                deck_id,
                AddDecisions { decisions },
            )
            .await
        })
    }

    // ── Similar Positions & Practice ─────────────────────────────────────────

    pub fn find_similar_positions(
        &self,
        position_id: Uuid,
        query: SimilarQuery,
    ) -> FacadeFuture<'_, SimilarPositions> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            similar_positions::find_similar(&self.state, position_id, query).await
        })
    }

    pub fn similar_occurrences(
        &self,
        pid: String,
        mid: Option<String>,
        after: Option<Uuid>,
    ) -> FacadeFuture<'_, similar_positions::Occurrences> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            similar_positions::sqlite::occurrences(self.state.library(), pid, mid, after).await
        })
    }

    /// Rank against a transient board without writing a match or a bookmark.
    pub fn find_similar_setup(
        &self,
        setup: PositionSetup,
        query: SimilarQuery,
    ) -> FacadeFuture<'_, SimilarPositions> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            similar_positions::find_external(&self.state, setup, query).await
        })
    }

    pub fn reveal_similar_practice_answer(
        &self,
        position_id: Uuid,
    ) -> FacadeFuture<'_, CheckerPracticeAnswer> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            similar_positions::reveal_practice_answer(&self.state, position_id).await
        })
    }

    pub fn evaluate_similar_practice(
        &self,
        position_id: Uuid,
        input: CheckerPracticeMove,
    ) -> FacadeFuture<'_, CheckerPracticeScore> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            similar_positions::score_practice_move(&self.state, position_id, input).await
        })
    }

    pub fn save_similar_practice_summary(
        &self,
        summary: SaveSimilarPracticeSummary,
    ) -> FacadeFuture<'_, SimilarPracticeSummary> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            similar_positions::save_similar_practice_summary_service(&self.state, summary).await
        })
    }

    pub fn list_similar_practice_history(
        &self,
        before: Option<Uuid>,
    ) -> FacadeFuture<'_, SimilarPracticeHistory> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            similar_positions::list_similar_practice_history_service(&self.state, before).await
        })
    }
}
