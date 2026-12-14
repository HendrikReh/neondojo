//! Analysis, match/game/position reads, review decisions, catalogs,
//! position rollouts, opening-book lookup, cube context/chances, game plans,
//! explanations, and annotations facade methods.

use super::{BackendFacade, FacadeFuture};
use crate::{
    analysis_catalog::{
        self, AnalysisCatalogPage, AnalysisCatalogQuery, AnalysisSelection,
        AnalysisSelectionUpdate, SelectedPositionAnalysis,
    },
    analysis_statistics::{
        self, JobAnalysisStatistics,
        catalog::{CatalogStatisticsQuery, MatchAnalysisStatistics},
    },
    analysis_timing::{self, AnalysisRemainingTime},
    annotations::{
        self, Annotation, AnnotationKind, AnnotationPage, AnnotationTag, AnnotationTagColor,
        AnnotationTagStyle, AnnotationUpdate, SearchQuery, TagQuery,
    },
    api::{
        self, JobRequest, MatchAnalysisEngine, MatchAnalysisQuery, MatchAnalysisRequest,
        MoveAnalysisQuery, PositionQuery,
    },
    benchmarks::estimate::{self, AnalysisTimeEstimate, EstimateQuery},
    cube_context::{self, CubeChances, CubeContext},
    domain_error::DomainError,
    game_plan::{self, GamePlans},
    imported_analysis::{self, ImportedAnalysisRecord, ImportedAnalysisSummary},
    model::{
        AnalysisComparisonRun, DiceStats, ImportWarning, Job, MatchGame, MoveAnalysisPage,
        Position, PositionPage,
    },
    move_assessments::{self, GameMoveAssessments, MoveAssessmentQuery},
    move_catalog::{self, GameDecisions, StoredMove},
    move_explanation::{self, MoveExplanation, MoveExplanationRequest},
    opening_book::{self, BookLookup},
    player_insights::luck::{self, MatchLuckSummary},
    position_rollouts::{self, CreateRolloutRequest, RolloutTargetQuery, RolloutTargetView},
    practice,
    review_decisions::{self, ReviewDecisionPage, ReviewQuery},
};
use uuid::Uuid;

impl BackendFacade {
    // ── Match, Game & Position Reads ─────────────────────────────────────────

    pub fn match_games(&self, match_id: Uuid) -> FacadeFuture<'_, Vec<MatchGame>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::get_match_games(&self.state, match_id).await
        })
    }

    pub fn match_import_warnings(&self, match_id: Uuid) -> FacadeFuture<'_, Vec<ImportWarning>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::get_match_import_warnings(&self.state, match_id).await
        })
    }

    pub fn match_dice(&self, match_id: Uuid, game_no: Option<i32>) -> FacadeFuture<'_, DiceStats> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::get_match_dice(&self.state, match_id, game_no).await
        })
    }

    /// Returns the stored SGF bytes for a match (same payload as `GET /api/matches/{id}/source`).
    pub fn match_source_bytes(&self, match_id: Uuid) -> FacadeFuture<'_, Vec<u8>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(api::get_match_source_sgf(&self.state, match_id)
                .await?
                .into_bytes())
        })
    }

    pub fn list_positions(&self, query: PositionQuery) -> FacadeFuture<'_, PositionPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::list_positions(&self.state, query).await
        })
    }

    pub fn get_position(&self, position_id: Uuid) -> FacadeFuture<'_, Position> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::get_position_by_id(&self.state, position_id).await
        })
    }

    pub fn list_position_jobs(
        &self,
        position_id: Uuid,
        engine_id: Option<MatchAnalysisEngine>,
    ) -> FacadeFuture<'_, Vec<Job>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            analysis_catalog::list_position_jobs(&self.state, position_id, engine_id).await
        })
    }

    pub fn delete_position_job(&self, position_id: Uuid, job_id: Uuid) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            analysis_catalog::remove_position_job(&self.state, position_id, job_id).await
        })
    }

    // ── Analysis Jobs, Rollouts, Catalog & Statistics ────────────────────────

    pub fn create_position_job(&self, request: JobRequest) -> FacadeFuture<'_, Job> {
        Box::pin(async move { Ok(self.submit_batch_position(request).await?.0) })
    }

    /// The boolean indicates whether this submission created the job.
    pub fn submit_batch_position(&self, request: JobRequest) -> FacadeFuture<'_, (Job, bool)> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::submit_position_job(&self.state, request).await
        })
    }

    /// Rebuild a legal, temporary variation from its original occurrence.
    pub fn evaluate_variation(
        &self,
        query: crate::variation::Request,
    ) -> FacadeFuture<'_, crate::variation::Evaluation> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            crate::variation::evaluate(&self.state, query).await
        })
    }

    pub fn rollout_summary(
        &self,
        query: RolloutTargetQuery,
    ) -> FacadeFuture<'_, position_rollouts::RolloutSummary> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_rollouts::summary(&self.state, query).await
        })
    }

    pub fn rollout_target(&self, query: RolloutTargetQuery) -> FacadeFuture<'_, RolloutTargetView> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_rollouts::target(&self.state, query).await
        })
    }

    pub fn create_rollout(&self, request: CreateRolloutRequest) -> FacadeFuture<'_, Job> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_rollouts::submit(&self.state, request).await
        })
    }

    pub fn latest_match_analysis(
        &self,
        match_id: Uuid,
        query: MatchAnalysisQuery,
    ) -> FacadeFuture<'_, Option<Job>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::get_latest_match_analysis(&self.state, match_id, query).await
        })
    }

    pub fn create_match_analysis(
        &self,
        match_id: Uuid,
        request: MatchAnalysisRequest,
    ) -> FacadeFuture<'_, Job> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::submit_match_analysis(&self.state, match_id, request).await
        })
    }

    pub fn list_match_analysis_jobs(
        &self,
        match_id: Uuid,
        game_no: Option<i32>,
    ) -> FacadeFuture<'_, Vec<AnalysisComparisonRun>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::get_match_analysis_jobs(&self.state, match_id, game_no).await
        })
    }

    pub fn move_analyses(
        &self,
        job_id: Uuid,
        query: MoveAnalysisQuery,
    ) -> FacadeFuture<'_, MoveAnalysisPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::list_move_analyses(&self.state, job_id, query).await
        })
    }

    pub fn job_remaining_time(&self, job_id: Uuid) -> FacadeFuture<'_, AnalysisRemainingTime> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            analysis_timing::load_remaining_time(&self.state, job_id).await
        })
    }

    pub fn estimate_analysis_time(
        &self,
        match_id: Uuid,
        query: EstimateQuery,
    ) -> FacadeFuture<'_, AnalysisTimeEstimate> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            estimate::estimate_match_analysis(&self.state, match_id, query).await
        })
    }

    pub fn list_analysis_catalog(
        &self,
        match_id: Uuid,
        query: AnalysisCatalogQuery,
    ) -> FacadeFuture<'_, AnalysisCatalogPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            analysis_catalog::list_catalog(&self.state, match_id, query).await
        })
    }

    pub fn select_displayed_analysis(
        &self,
        match_id: Uuid,
        analysis_id: Option<String>,
    ) -> FacadeFuture<'_, AnalysisSelection> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            analysis_catalog::select_analysis(
                &self.state,
                match_id,
                AnalysisSelectionUpdate { analysis_id },
            )
            .await
        })
    }

    pub fn delete_analysis_entry<'a>(
        &'a self,
        match_id: Uuid,
        analysis_id: &'a str,
        source_revision: i64,
    ) -> FacadeFuture<'a, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            analysis_catalog::delete_analysis_entry(
                &self.state,
                match_id,
                analysis_id,
                source_revision,
            )
            .await
        })
    }

    pub fn get_position_analysis_result<'a>(
        &'a self,
        position_id: Uuid,
        analysis_id: Option<&'a str>,
    ) -> FacadeFuture<'a, Option<SelectedPositionAnalysis>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            analysis_catalog::load_position_result(&self.state, position_id, analysis_id).await
        })
    }

    pub fn get_match_statistics(
        &self,
        match_id: Uuid,
        query: CatalogStatisticsQuery,
    ) -> FacadeFuture<'_, MatchAnalysisStatistics> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            analysis_statistics::catalog::load_match_statistics(&self.state, match_id, query).await
        })
    }

    pub fn get_job_statistics(&self, job_id: Uuid) -> FacadeFuture<'_, JobAnalysisStatistics> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(analysis_statistics::load_statistics(&self.state, job_id).await?)
        })
    }

    pub fn get_match_luck(&self, match_id: Uuid) -> FacadeFuture<'_, Option<MatchLuckSummary>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            luck::load_match_luck(&self.state, match_id).await
        })
    }

    pub fn calculate_match_luck(&self, match_id: Uuid) -> FacadeFuture<'_, MatchLuckSummary> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            luck::calculate_match_luck_service(&self.state, match_id).await
        })
    }

    // ── Move Assessments, Move Catalog, Review & Imported Analysis ───────────

    pub fn get_move_assessments(
        &self,
        match_id: Uuid,
        query: MoveAssessmentQuery,
    ) -> FacadeFuture<'_, GameMoveAssessments> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            move_assessments::load_move_assessments(&self.state, match_id, query).await
        })
    }

    pub fn history_marks(
        &self,
        match_id: Uuid,
        game_no: i32,
    ) -> FacadeFuture<'_, std::collections::HashMap<Uuid, crate::move_catalog::HistoryMarks>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            crate::move_catalog::sqlite::history_marks(&self.state, match_id, game_no).await
        })
    }

    pub fn get_move_catalog(
        &self,
        match_id: Uuid,
        game_no: i32,
    ) -> FacadeFuture<'_, GameDecisions> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            move_catalog::load_game_decisions(&self.state, match_id, game_no).await
        })
    }

    pub fn get_move(&self, move_id: Uuid) -> FacadeFuture<'_, StoredMove> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            move_catalog::load_move(&self.state, move_id).await
        })
    }

    pub fn list_review_decisions(
        &self,
        match_id: Uuid,
        query: ReviewQuery,
    ) -> FacadeFuture<'_, ReviewDecisionPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(review_decisions::load_review(&self.state, match_id, query).await?)
        })
    }

    pub fn get_imported_analysis(
        &self,
        match_id: Uuid,
    ) -> FacadeFuture<'_, ImportedAnalysisSummary> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            imported_analysis::load_match_summary(&self.state, match_id).await
        })
    }

    pub fn get_position_imported_analysis(
        &self,
        position_id: Uuid,
    ) -> FacadeFuture<'_, Vec<ImportedAnalysisRecord>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            imported_analysis::load_position_records(&self.state, position_id).await
        })
    }

    pub fn get_move_imported_analysis(
        &self,
        move_id: Uuid,
    ) -> FacadeFuture<'_, Vec<ImportedAnalysisRecord>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            imported_analysis::load_move_records(&self.state, move_id).await
        })
    }

    pub fn get_imported_rollout(
        &self,
        analysis_id: Uuid,
        candidate_slot: Option<u8>,
    ) -> FacadeFuture<'_, crate::import::XgRolloutDetail> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            imported_analysis::rollout::load(&self.state, analysis_id, candidate_slot).await
        })
    }

    // ── Opening Book, Cube Context/Chances, Game Plans & Explanations ────────

    pub fn lookup_opening_book_position(&self, position_id: Uuid) -> FacadeFuture<'_, BookLookup> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            opening_book::lookup_position_book(&self.state, position_id).await
        })
    }

    /// Synchronous, database-free match equity & take-point context for a cube decision.
    pub fn get_cube_context(
        &self,
        match_id: &str,
        doubler: i32,
    ) -> Result<CubeContext, DomainError> {
        cube_context::cube_context(match_id, doubler).map_err(DomainError::invalid)
    }

    pub fn calculate_cube_chances<'a>(
        &'a self,
        position: &'a Position,
        response: bool,
    ) -> FacadeFuture<'a, CubeChances> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(practice::evaluation::cube_chances(&self.state, position, response).await?)
        })
    }

    /// Synchronous, database-free game-plan classification for both sides.
    pub fn classify_game_plans(&self, board: &[i32; 26]) -> Result<GamePlans, DomainError> {
        game_plan::classify(board).map_err(DomainError::invalid)
    }

    /// Synchronous, database-free deterministic move explanation.
    pub fn explain_move(
        &self,
        request: &MoveExplanationRequest,
    ) -> Result<MoveExplanation, DomainError> {
        move_explanation::explain(request).map_err(DomainError::invalid)
    }

    // ── Annotations & Tags ───────────────────────────────────────────────────

    pub fn get_annotations(&self, kind: AnnotationKind, id: Uuid) -> FacadeFuture<'_, Annotation> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            annotations::load_target_annotation(&self.state, kind, id).await
        })
    }

    pub fn save_annotations(
        &self,
        kind: AnnotationKind,
        id: Uuid,
        update: AnnotationUpdate,
    ) -> FacadeFuture<'_, Annotation> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            annotations::save_target_annotation(&self.state, kind, id, update).await
        })
    }

    pub fn search_annotations(&self, query: SearchQuery) -> FacadeFuture<'_, AnnotationPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            annotations::run_search_annotations(&self.state, query).await
        })
    }

    pub fn list_tags(&self, query: TagQuery) -> FacadeFuture<'_, Vec<String>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            annotations::list_annotation_tags(&self.state, query).await
        })
    }

    pub fn annotation_tag_names(&self) -> FacadeFuture<'_, Vec<String>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            annotations::sqlite::tag_names(self.state.library()).await
        })
    }

    pub fn annotation_tag_styles(&self) -> FacadeFuture<'_, Vec<AnnotationTagStyle>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            annotations::sqlite::tag_styles(self.state.library()).await
        })
    }

    pub fn set_annotation_tag_color(
        &self,
        name: String,
        color: Option<AnnotationTagColor>,
    ) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            annotations::sqlite::set_tag_color(self.state.library(), name, color).await
        })
    }

    pub fn annotation_tag_catalog(&self) -> FacadeFuture<'_, Vec<AnnotationTag>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            annotations::sqlite::tag_catalog(self.state.library()).await
        })
    }

    pub fn create_annotation_tag(&self, name: String) -> FacadeFuture<'_, String> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            annotations::sqlite::create_tag(self.state.library(), name).await
        })
    }

    pub fn rename_annotation_tag(&self, from: String, to: String) -> FacadeFuture<'_, String> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            annotations::sqlite::rename_tag(self.state.library(), from, to).await
        })
    }

    pub fn remove_annotation_tag(&self, name: String, expected_uses: i64) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            annotations::sqlite::remove_tag(self.state.library(), name, expected_uses).await
        })
    }

    pub fn game_move_annotations(
        &self,
        match_id: Uuid,
        game_no: i32,
    ) -> FacadeFuture<'_, Vec<Annotation>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            annotations::load_game_move_annotations(&self.state, match_id, game_no).await
        })
    }
}
