use super::{ErrorBody, Health, VersionInfo, analysis, jobs, matches};
use crate::engine::{Analysis, Candidate, DiceEvaluation, Distribution};
use crate::json_errors::Json;
use crate::model::*;


pub struct ApiDoc;
impl OpenApi for ApiDoc {
    fn openapi() -> utoipa::openapi::OpenApi {
        let mut doc = BaseApiDoc::openapi();
        doc.merge(crate::settings::SettingsDoc::openapi());
        doc.merge(crate::configuration::ConfigurationDoc::openapi());
        doc.merge(crate::profiles::ProfilesDoc::openapi());
        doc.merge(crate::benchmarks::BenchmarkDoc::openapi());
        doc.merge(crate::engine_matches::EngineMatchDoc::openapi());
        doc.merge(crate::benchmarks::estimate::EstimateDoc::openapi());
        doc.merge(crate::analysis_timing::TimingDoc::openapi());
        doc.merge(crate::play::PlayDoc::openapi());
        doc.merge(crate::study::StudyDoc::openapi());
        doc.merge(crate::match_assessment::AssessmentDoc::openapi());
        doc.merge(crate::recurring_mistakes::RecurringMistakesDoc::openapi());
        doc.merge(crate::opening_book::OpeningBookDoc::openapi());
        doc.merge(crate::imported_analysis::ImportedAnalysisDoc::openapi());
        doc.merge(crate::analysis_catalog::AnalysisCatalogDoc::openapi());
        doc.merge(crate::databases::DatabaseDoc::openapi());
        doc.merge(crate::duplicate_matches::DuplicateMatchesDoc::openapi());
        doc.merge(crate::database_backup::BackupDoc::openapi());
        doc.merge(crate::player_directory::openapi());
        doc.merge(crate::move_catalog::MoveCatalogDoc::openapi());
        doc.merge(crate::position_rollouts::RolloutDoc::openapi());
        doc.merge(crate::annotations::AnnotationDoc::openapi());
        doc.merge(crate::learning::LearningDoc::openapi());
        doc.merge(crate::learning::daily_doc());
        doc.merge(crate::analysis_statistics::StatisticsDoc::openapi());
        doc.merge(crate::analysis_statistics::catalog::CatalogStatisticsDoc::openapi());
        doc.merge(crate::position_browser::PositionBrowserDoc::openapi());
        doc.merge(crate::similar_positions::SimilarPositionsDoc::openapi());
        doc.merge(crate::similar_positions::SimilarPracticeHistoryDoc::openapi());
        doc.merge(crate::position_bookmarks::PositionBookmarksDoc::openapi());
        doc.merge(crate::move_assessments::MoveAssessmentsDoc::openapi());
        doc.merge(crate::review_decisions::ReviewDoc::openapi());
        doc.merge(crate::game_plan::GamePlanDoc::openapi());
        doc.merge(crate::cube_context::CubeContextDoc::openapi());
        doc.merge(crate::move_explanation::MoveExplanationDoc::openapi());
        doc
    }
}

pub(super) async fn openapi() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}
