//! Benchmarks, engine match duels, and direct path-based database backup/restore facade methods.

use super::{BackendFacade, FacadeFuture};
use crate::{
    benchmarks::{
        self, BenchmarkHistory, BenchmarkReference, BenchmarkRequest, BenchmarkRun,
        BenchmarkStatus, PlayBenchmarkRequest,
    },
    database_backup::{self, BackupCheck, BackupTargetCounts},
    engine_matches::{self, CreateSeries, Series, SeriesDetails, SeriesPage},
    model::MatchSummary,
};
use std::path::{Path, PathBuf};
use uuid::Uuid;

impl BackendFacade {
    pub fn benchmark_reference(&self) -> BenchmarkReference {
        benchmarks::reference()
    }

    pub fn list_benchmarks(&self) -> FacadeFuture<'_, BenchmarkHistory> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            benchmarks::list_history(&self.state).await
        })
    }

    pub fn start_benchmark(
        &self,
        request: BenchmarkRequest,
    ) -> FacadeFuture<'_, Vec<BenchmarkRun>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            benchmarks::start_analysis_benchmarks(&self.state, request).await
        })
    }

    pub fn start_play_benchmark(
        &self,
        request: Option<PlayBenchmarkRequest>,
    ) -> FacadeFuture<'_, BenchmarkRun> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            benchmarks::start_play_benchmark(&self.state, request).await
        })
    }

    pub fn cancel_benchmark(&self, id: Uuid) -> FacadeFuture<'_, BenchmarkRun> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            benchmarks::cancel_benchmark(&self.state, id).await
        })
    }

    pub fn delete_benchmark(&self, id: Uuid) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            benchmarks::remove_benchmark(&self.state, id).await
        })
    }

    pub fn benchmark_status(&self) -> FacadeFuture<'_, BenchmarkStatus> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            benchmarks::read_status(&self.state).await
        })
    }

    pub fn list_engine_matches(&self, before: Option<Uuid>) -> FacadeFuture<'_, SeriesPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            engine_matches::list_series(&self.state, before).await
        })
    }

    pub fn get_engine_match(&self, id: Uuid, offset: i32) -> FacadeFuture<'_, SeriesDetails> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            engine_matches::series_details(&self.state, id, offset).await
        })
    }

    pub fn start_engine_match(&self, request: CreateSeries) -> FacadeFuture<'_, Series> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            engine_matches::create_series(&self.state, request).await
        })
    }

    pub fn cancel_engine_match(&self, id: Uuid) -> FacadeFuture<'_, Series> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            engine_matches::cancel_series(&self.state, id).await
        })
    }

    pub fn resume_engine_match(&self, id: Uuid) -> FacadeFuture<'_, Series> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            engine_matches::resume_series(&self.state, id).await
        })
    }

    pub fn delete_engine_match(&self, id: Uuid) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            engine_matches::delete_series(&self.state, id).await
        })
    }

    pub fn engine_match_sgf(&self, id: Uuid, index: i32) -> FacadeFuture<'_, String> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            engine_matches::series_sgf(&self.state, id, index).await
        })
    }

    pub fn engine_match_library_entry(
        &self,
        id: Uuid,
        index: i32,
    ) -> FacadeFuture<'_, MatchSummary> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            engine_matches::series_library_match(&self.state, id, index).await
        })
    }

    pub fn backup_target_counts(&self) -> FacadeFuture<'_, BackupTargetCounts> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            database_backup::read_target_counts_in(&self.state).await
        })
    }

    /// Exports a full portable NeonDojo database backup directly to a local file
    /// path (or directory) without streaming through HTTP.
    pub fn export_backup_to_path<'a>(&'a self, destination: &'a Path) -> FacadeFuture<'a, PathBuf> {
        Box::pin(async move { database_backup::export_to_path(&self.state, destination).await })
    }

    /// Inspects a local `.neondojo-sqlite` archive directly from disk using
    /// `state.backup.transfer` concurrency protection.
    pub fn check_backup_path<'a>(&'a self, path: &'a Path) -> FacadeFuture<'a, BackupCheck> {
        Box::pin(async move { database_backup::check_path(&self.state, path).await })
    }

    pub fn previous_library_generation(&self) -> FacadeFuture<'_, Option<PathBuf>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            database_backup::previous_generation(&self.state).await
        })
    }

    /// Switches to the previous library generation reviewed by the caller.
    pub fn switch_previous_library_generation<'a>(
        &'a self,
        expected: &'a Path,
    ) -> FacadeFuture<'a, ()> {
        Box::pin(
            async move { database_backup::switch_previous_generation(&self.state, expected).await },
        )
    }

    /// Restores a local `.neondojo-sqlite` archive directly from disk, taking
    /// the exclusive restore admission and request-drain write lock.
    pub fn restore_backup_path<'a>(
        &'a self,
        path: &'a Path,
        replace: bool,
    ) -> FacadeFuture<'a, ()> {
        Box::pin(async move { database_backup::restore_path(&self.state, path, replace).await })
    }
}
