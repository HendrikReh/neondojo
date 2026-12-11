//! Player directory and virtual player profile facade methods.

use super::{BackendFacade, FacadeFuture};
use crate::player_directory::{
    self, MyPlayerProfile, PlayerAliasWrite, PlayerDetails, PlayerMerge, PlayerNameWrite,
    PlayerPage, PlayerProfileWrite, PlayerQuery, VirtualPlayerDetails, VirtualPlayerList,
    VirtualPlayerMember,
};
use uuid::Uuid;

impl BackendFacade {
    pub fn list_players(&self, query: PlayerQuery) -> FacadeFuture<'_, PlayerPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            player_directory::list_players_service(&self.state, query).await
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
}
