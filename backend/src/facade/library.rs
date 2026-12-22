//! Match library, databases, direct path import/export, and duplicate finder facade methods.

use super::{BackendFacade, FacadeFuture};
use crate::{
    api,
    databases::{
        self, ActionResponse, Database, DatabaseMatch, DatabaseWrite, ExportFormat, ExportRequest,
        LibraryAction, LibraryPage, LibraryQuery, MatchEdit, MatchEditTarget, MetadataWrite,
    },
    duplicate_matches::{self, DuplicateMatchPage, DuplicateMatchQuery},
    model::{ImportResponse, MatchSummary},
    position_browser::{
        self, CreateLibraryFilter, LibraryFilterDefinition, SavedLibraryFilter, UpdateLibraryFilter,
    },
};
use std::path::{Path, PathBuf};
use uuid::Uuid;

impl BackendFacade {
    pub fn list_databases(&self) -> FacadeFuture<'_, Vec<Database>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::list_databases_service(&self.state).await
        })
    }

    pub fn create_database(&self, input: DatabaseWrite) -> FacadeFuture<'_, Database> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::create_database_service(&self.state, input).await
        })
    }

    pub fn rename_database(&self, id: Uuid, input: DatabaseWrite) -> FacadeFuture<'_, Database> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::update_database_service(&self.state, id, input).await
        })
    }

    pub fn delete_database(
        &self,
        id: Uuid,
        version: i64,
        delete_matches: bool,
    ) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::delete_database_service(&self.state, id, version, delete_matches).await
        })
    }

    pub fn empty_database(&self, id: Uuid, version: i64) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::clear_database_service(&self.state, id, version).await
        })
    }

    pub fn search_matches(&self, query: LibraryQuery) -> FacadeFuture<'_, LibraryPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::browse_in(&self.state, query).await
        })
    }

    /// The matches "Analyze unrated matches" queues for a real profile, or a
    /// virtual profile when `virtual_profile` is set: rated sides without a
    /// complete performance rating and no whole-match analysis queued,
    /// running or completed. Newest played first.
    pub fn unrated_match_ids(
        &self,
        player_id: Uuid,
        virtual_profile: bool,
    ) -> FacadeFuture<'_, Vec<Uuid>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::unrated_match_ids_in(&self.state, player_id, virtual_profile).await
        })
    }

    /// Analyzable matches in `database_id` (or all library databases when `None`)
    /// without a queued, running, or completed whole-match analysis for the
    /// current source revision and without reviewable imported analysis.
    pub fn unanalyzed_match_ids(&self, database_id: Option<Uuid>) -> FacadeFuture<'_, Vec<Uuid>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::unanalyzed_match_ids_in(&self.state, database_id).await
        })
    }

    /// All eligible distinct match IDs in the applied search, across every page.
    pub fn library_insights(
        &self,
        query: LibraryQuery,
    ) -> FacadeFuture<'_, databases::LibraryInsights> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::library_insights(self.state.library(), query).await
        })
    }

    pub fn filtered_analysis_ids(&self, query: LibraryQuery) -> FacadeFuture<'_, Vec<Uuid>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::filtered_analysis_ids(self.state.library(), query).await
        })
    }

    pub fn list_saved_library_filters(&self) -> FacadeFuture<'_, Vec<SavedLibraryFilter>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::list_saved_filters(&self.state).await
        })
    }

    pub fn save_library_filter(
        &self,
        input: CreateLibraryFilter,
    ) -> FacadeFuture<'_, SavedLibraryFilter> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::create_saved_filter(&self.state, input).await
        })
    }

    pub fn update_library_filter(
        &self,
        id: Uuid,
        input: UpdateLibraryFilter,
    ) -> FacadeFuture<'_, SavedLibraryFilter> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::update_saved_filter(&self.state, id, input).await
        })
    }

    pub fn delete_library_filter(&self, id: Uuid, expected_version: i64) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            position_browser::delete_saved_filter::<LibraryFilterDefinition>(
                &self.state,
                id,
                expected_version,
            )
            .await
        })
    }

    pub fn library_analysis_statuses<'a>(
        &'a self,
        match_ids: &'a [Uuid],
        changed_job: Option<Uuid>,
    ) -> FacadeFuture<'a, Vec<(Uuid, Option<String>)>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(
                databases::library_analysis_statuses_in(&self.state, match_ids, changed_job)
                    .await?,
            )
        })
    }

    pub fn library_bulk_job_statuses<'a>(
        &'a self,
        job_ids: &'a [Uuid],
    ) -> FacadeFuture<'a, Vec<databases::LibraryBulkJobStatus>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(databases::library_bulk_job_statuses_in(&self.state, job_ids).await?)
        })
    }

    pub fn get_match(&self, id: Uuid) -> FacadeFuture<'_, MatchSummary> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::get_match_by_id(&self.state, id).await
        })
    }

    pub fn get_match_metadata(&self, id: Uuid) -> FacadeFuture<'_, DatabaseMatch> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::get_metadata_service(&self.state, id).await
        })
    }

    pub fn update_match_metadata(
        &self,
        id: Uuid,
        input: MetadataWrite,
    ) -> FacadeFuture<'_, DatabaseMatch> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::update_metadata_service(&self.state, id, input).await
        })
    }

    pub fn get_match_edit_rows(&self, ids: Vec<Uuid>) -> FacadeFuture<'_, Vec<DatabaseMatch>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::match_edit::load(self.state.library(), ids).await
        })
    }

    pub fn edit_matches(
        &self,
        targets: Vec<MatchEditTarget>,
        edit: MatchEdit,
    ) -> FacadeFuture<'_, Vec<Uuid>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::match_edit::save(self.state.library(), targets, edit).await
        })
    }

    pub fn apply_library_action(&self, action: LibraryAction) -> FacadeFuture<'_, ActionResponse> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::apply_actions_service(&self.state, action).await
        })
    }

    pub fn delete_matches(
        &self,
        match_ids: Vec<Uuid>,
        database_id: Option<Uuid>,
    ) -> FacadeFuture<'_, ActionResponse> {
        self.apply_library_action(LibraryAction {
            action: "delete".into(),
            match_ids,
            database_id,
            target_database_id: None,
            add_tags: Vec::new(),
            remove_tags: Vec::new(),
        })
    }

    pub fn move_matches(
        &self,
        match_ids: Vec<Uuid>,
        database_id: Option<Uuid>,
        target_database_id: Uuid,
    ) -> FacadeFuture<'_, ActionResponse> {
        self.apply_library_action(LibraryAction {
            action: "move".into(),
            match_ids,
            database_id,
            target_database_id: Some(target_database_id),
            add_tags: Vec::new(),
            remove_tags: Vec::new(),
        })
    }

    pub fn copy_matches(
        &self,
        match_ids: Vec<Uuid>,
        database_id: Option<Uuid>,
        target_database_id: Uuid,
    ) -> FacadeFuture<'_, ActionResponse> {
        self.apply_library_action(LibraryAction {
            action: "copy".into(),
            match_ids,
            database_id,
            target_database_id: Some(target_database_id),
            add_tags: Vec::new(),
            remove_tags: Vec::new(),
        })
    }

    pub fn find_duplicates(
        &self,
        query: DuplicateMatchQuery,
    ) -> FacadeFuture<'_, DuplicateMatchPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            duplicate_matches::find_in(&self.state, query).await
        })
    }

    /// Imports a local match file directly from disk.
    pub fn import_match_path<'a>(
        &'a self,
        path: &'a Path,
        database_id: Option<Uuid>,
    ) -> FacadeFuture<'a, ImportResponse> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::import_match_from_path(&self.state, path, database_id).await
        })
    }

    /// Exports one match (original/SGF/XG) or multiple matches (ZIP) directly
    /// to `destination` (either a target file path or an existing directory).
    pub fn export_matches_to_path<'a>(
        &'a self,
        match_ids: Vec<Uuid>,
        format: ExportFormat,
        destination: &'a Path,
    ) -> FacadeFuture<'a, PathBuf> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            databases::export_to_path_service(
                &self.state,
                ExportRequest { match_ids, format },
                destination,
            )
            .await
        })
    }
}
