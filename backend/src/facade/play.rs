//! Live bot-play session lifecycle, actions, mode/feedback, review, SGF export,
//! and legal checker-path facade methods.

use super::{BackendFacade, FacadeFuture};
use crate::{
    domain_error::DomainError,
    play::{
        self, CheckerTurn, CreatePlaySession, FeedbackOperation, PlayAction, PlayActionRequest,
        PlayFeedbackRequest, PlayHistorySnapshots, PlayModeRequest, PlayReviewRequest, PlaySession,
    },
};
use uuid::Uuid;

impl BackendFacade {
    /// Synchronous, database-free legal checker turn paths in absolute coordinates.
    pub fn checker_turns(
        &self,
        board: &[i32; 26],
        player: i32,
        dice: [i32; 2],
    ) -> Result<Vec<CheckerTurn>, DomainError> {
        play::compute_checker_turns(board, player, dice)
    }

    pub fn list_play_sessions(&self) -> FacadeFuture<'_, Vec<PlaySession>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            play::list_sessions_service(&self.state).await
        })
    }

    pub fn get_play_session(&self, id: Uuid) -> FacadeFuture<'_, PlaySession> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            play::get_session_service(&self.state, id).await
        })
    }

    pub fn create_play_session(&self, request: CreatePlaySession) -> FacadeFuture<'_, PlaySession> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            play::create_session_service(&self.state, request).await
        })
    }

    pub fn resume_play_session(&self, id: Uuid, version: i64) -> FacadeFuture<'_, PlaySession> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            play::act_in_session_service(
                &self.state,
                id,
                PlayActionRequest {
                    decision_id: None,
                    version,
                    action: PlayAction::Resume,
                    move_index: None,
                    resign_level: None,
                },
            )
            .await
        })
    }

    pub fn pause_play_session(&self, id: Uuid, version: i64) -> FacadeFuture<'_, PlaySession> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            play::act_in_session_service(
                &self.state,
                id,
                PlayActionRequest {
                    decision_id: None,
                    version,
                    action: PlayAction::Pause,
                    move_index: None,
                    resign_level: None,
                },
            )
            .await
        })
    }

    pub fn act_in_play_session(
        &self,
        id: Uuid,
        request: PlayActionRequest,
    ) -> FacadeFuture<'_, PlaySession> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            play::act_in_session_service(&self.state, id, request).await
        })
    }

    pub fn change_play_mode(
        &self,
        id: Uuid,
        request: PlayModeRequest,
    ) -> FacadeFuture<'_, PlaySession> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            play::change_mode_service(&self.state, id, request).await
        })
    }

    pub fn update_play_feedback(
        &self,
        id: Uuid,
        request: PlayFeedbackRequest,
    ) -> FacadeFuture<'_, PlaySession> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            play::update_feedback_service(&self.state, id, request).await
        })
    }

    pub fn play_hint(
        &self,
        id: Uuid,
        version: i64,
        decision_id: Option<Uuid>,
    ) -> FacadeFuture<'_, PlaySession> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            play::update_feedback_service(
                &self.state,
                id,
                PlayFeedbackRequest {
                    version,
                    operation: FeedbackOperation::Hint,
                    decision_id,
                },
            )
            .await
        })
    }

    pub fn play_history(&self, id: Uuid, version: i64) -> FacadeFuture<'_, PlayHistorySnapshots> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            play::history_snapshots_service(&self.state, id, version).await
        })
    }

    pub fn review_play_session(
        &self,
        id: Uuid,
        request: PlayReviewRequest,
    ) -> FacadeFuture<'_, PlaySession> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            play::review_session_service(&self.state, id, request).await
        })
    }

    pub fn play_session_sgf(&self, id: Uuid) -> FacadeFuture<'_, String> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            play::export_session_sgf_service(&self.state, id).await
        })
    }

    pub fn delete_play_session(&self, id: Uuid) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            play::delete_session_service(&self.state, id).await
        })
    }
}
