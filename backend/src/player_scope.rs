//! One person can appear under several names: a bot match records "Hendrik",
//! an online import the site's account name. The player directory groups
//! those names as aliases of one profile, and a virtual profile groups real
//! profiles, such as the same person's accounts on several sites. This module
//! is the one place that decides which matches and names belong to a chosen
//! player; mistake statistics, the decision search, transfer practice, the
//! player directory and the library follow it.
//!
//! NeonDojo bot matches catalogue their human side like an import, under the
//! NeonDojo platform. The views `player_match_sides` and `virtual_player_sides`
//! define a real profile's sides and a virtual profile's members' sides, and
//! which of them can enter a performance rating.

pub(crate) mod sqlite;



/// The source of the sides `mp.side` one player scope played in the match
/// `m`; append the bound profile or virtual profile id.
pub(crate) fn match_sides_from(virtual_profile: bool) -> &'static str {
    if virtual_profile {
        "FROM virtual_player_sides mp WHERE mp.match_id=m.id AND mp.virtual_id="
    } else {
        "FROM match_players mp JOIN player_aliases a ON a.id=mp.alias_id WHERE mp.match_id=m.id AND a.profile_id="
    }
}






