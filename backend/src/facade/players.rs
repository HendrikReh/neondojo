//! Player directory and virtual player profile facade methods.

use super::{BackendFacade, FacadeFuture};
use crate::player_directory::{
    self, MyPlayerProfile, PlayerAliasWrite, PlayerDetails, PlayerMerge, PlayerNameWrite,
    PlayerPage, PlayerProfileWrite, PlayerQuery, VirtualPlayerDetails, VirtualPlayerList,
    VirtualPlayerMember,
};
use crate::player_insights::{
    self, InsightFocus, PlayerInsights, PlayerStats, PlayerStatsQuery, luck::LuckProgress,
};
use uuid::Uuid;

impl BackendFacade {
    /// Recompute comparison totals using the decisions counted by every selected profile.
    pub fn compare_common_decisions(
        &self,
        request: player_directory::CommonDecisions,
    ) -> FacadeFuture<'_, player_directory::RatingComparison> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            self.state
                .library()
                .read(move |db| Ok(request.calculate(db)?))
                .await
        })
    }

    /// Match saved external XG analyses to this player's eligible history.
    pub fn xg_reference<'a>(
        &'a self,
        folder: std::path::PathBuf,
        history: &'a [player_directory::PlayerRatingPoint],
    ) -> FacadeFuture<'a, player_directory::XgReference> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::xg_reference(&self.state, folder, history).await
        })
    }

    pub fn list_players(&self, query: PlayerQuery) -> FacadeFuture<'_, PlayerPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::list_players_service(&self.state, query).await
        })
    }

    /// Visit every row in the selected player's match table, ignoring pagination.
    pub fn visit_player_matches(
        &self,
        query: crate::databases::LibraryQuery,
        visit: impl FnMut(
            crate::databases::DatabaseMatch,
        ) -> Result<(), crate::domain_error::DomainError>
        + Send
        + 'static,
    ) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(crate::databases::visit_player_matches(self.state.library(), query, visit).await?)
        })
    }

    /// Resolve visible and pinned IDs in one library snapshot, omitting removed profiles.
    pub fn player_directory_entries(
        &self,
        ids: Vec<Uuid>,
    ) -> FacadeFuture<'_, Vec<player_directory::DirectoryEntry>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            self.state
                .library()
                .read(move |db| player_directory::sqlite::directory_entries(db, &ids))
                .await
        })
    }

    pub fn preview_player_merge(
        &self,
        target: Uuid,
        source: Uuid,
    ) -> FacadeFuture<'_, player_directory::PlayerMergePreview> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            self.state
                .library()
                .read(move |db| player_directory::sqlite::merge_preview(db, target, source))
                .await
        })
    }

    /// Recheck both identities, membership and counts before writing.
    pub fn confirm_player_merge(
        &self,
        preview: player_directory::PlayerMergePreview,
    ) -> FacadeFuture<'_, PlayerDetails> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            let input = PlayerMerge {
                source_id: preview.source.profile.id,
                version: preview.target.profile.version,
                source_version: preview.source.profile.version,
            };
            player_directory::sqlite::merge(
                self.state.library(),
                preview.target.profile.id,
                input,
                Some(preview),
            )
            .await
        })
    }

    pub fn get_player_summary(&self, id: Uuid) -> FacadeFuture<'_, PlayerDetails> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::get_player_details_service(&self.state, id).await
        })
    }

    pub fn update_player(
        &self,
        id: Uuid,
        input: PlayerNameWrite,
    ) -> FacadeFuture<'_, PlayerDetails> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::update_player_service(&self.state, id, input).await
        })
    }

    pub fn update_player_profile(
        &self,
        id: Uuid,
        input: PlayerProfileWrite,
    ) -> FacadeFuture<'_, PlayerDetails> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::update_player_profile_service(&self.state, id, input).await
        })
    }

    pub fn merge_players(&self, id: Uuid, input: PlayerMerge) -> FacadeFuture<'_, PlayerDetails> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::merge_players_service(&self.state, id, input).await
        })
    }

    pub fn add_player_alias(
        &self,
        id: Uuid,
        input: PlayerAliasWrite,
    ) -> FacadeFuture<'_, PlayerDetails> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::add_player_alias_service(&self.state, id, input).await
        })
    }

    pub fn list_virtual_profiles(&self) -> FacadeFuture<'_, VirtualPlayerList> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::list_virtual_service(&self.state).await
        })
    }

    pub fn get_virtual_profile(&self, id: Uuid) -> FacadeFuture<'_, VirtualPlayerDetails> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::get_virtual_service(&self.state, id).await
        })
    }

    pub fn list_virtual_profile_members(
        &self,
        id: Uuid,
    ) -> FacadeFuture<'_, Vec<VirtualPlayerMember>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::list_virtual_members_service(&self.state, id).await
        })
    }

    pub fn create_virtual_profile(&self, name: String) -> FacadeFuture<'_, VirtualPlayerDetails> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::create_virtual_service(&self.state, &name).await
        })
    }

    pub fn update_virtual_profile(
        &self,
        id: Uuid,
        name: String,
        version: i64,
    ) -> FacadeFuture<'_, VirtualPlayerDetails> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::rename_virtual_service(&self.state, id, &name, version).await
        })
    }

    pub fn delete_virtual_profile(&self, id: Uuid, version: i64) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::delete_virtual_service(&self.state, id, version).await
        })
    }

    pub fn add_virtual_member(
        &self,
        id: Uuid,
        profile_id: Uuid,
        version: i64,
    ) -> FacadeFuture<'_, VirtualPlayerDetails> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::add_virtual_member_service(&self.state, id, profile_id, version).await
        })
    }

    pub fn remove_virtual_member(
        &self,
        id: Uuid,
        profile_id: Uuid,
        version: i64,
    ) -> FacadeFuture<'_, VirtualPlayerDetails> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::remove_virtual_member_service(&self.state, id, profile_id, version)
                .await
        })
    }

    pub fn get_my_player_profile(&self) -> FacadeFuture<'_, MyPlayerProfile> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::get_my_profile_service(&self.state).await
        })
    }

    pub fn set_my_player_profile(&self, id: Option<Uuid>) -> FacadeFuture<'_, MyPlayerProfile> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::set_my_profile_service(&self.state, id).await
        })
    }

    /// Record, rates per match length, rivals, dice and luck of one player.
    pub fn get_player_stats(&self, query: PlayerStatsQuery) -> FacadeFuture<'_, PlayerStats> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_insights::stats_service(&self.state, query).await
        })
    }

    /// Lightweight read after a batch. Does not rescan decisions, dice or eligibility.
    pub fn get_player_luck(
        &self,
        query: PlayerStatsQuery,
    ) -> FacadeFuture<'_, player_insights::LuckStats> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            self.state
                .library()
                .read(move |db| -> Result<_, crate::domain_error::DomainError> {
                    player_insights::sqlite::require(db, query.player)?;
                    Ok(player_insights::sqlite::luck_stats(db, &query)?)
                })
                .await
        })
    }

    /// The player's rates by game plan, cube side, theme and coach's note
    /// against their opponents.
    pub fn get_player_insights(&self, query: PlayerStatsQuery) -> FacadeFuture<'_, PlayerInsights> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_insights::insights_service(&self.state, query).await
        })
    }

    /// The player's largest errors of one insight as `DecisionHit` JSON.
    pub fn list_player_insight_decisions(
        &self,
        query: PlayerStatsQuery,
        focus: InsightFocus,
        limit: usize,
    ) -> FacadeFuture<'_, Vec<serde_json::Value>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_insights::decisions_service(&self.state, query, focus, limit).await
        })
    }

    /// Calculate the luck of up to `max_matches` more matches of the player.
    pub fn calculate_player_luck(
        &self,
        query: PlayerStatsQuery,
        max_matches: usize,
    ) -> FacadeFuture<'_, LuckProgress> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_insights::luck::calculate_service(&self.state, query, max_matches).await
        })
    }
}
