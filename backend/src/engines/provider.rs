//! The engine provider registry: identity, names, verified depths and
//! capabilities of every supported engine.
//!
//! Stored data, settings and HTTP contracts keep the engine ID strings
//! (`gnubg`, `bgsage`, `neongammon`, `tachiai`, `puretd`). Code parses them into
//! [`EngineId`] and asks a
//! capability instead of comparing strings, so each rule that differs between
//! engines is decided once here and a new engine is a compile error at every
//! decision it has to make. Unknown IDs parse to `None` and fail closed; no
//! caller falls back to another engine.

use anyhow::{Result, anyhow};

/// One supported engine. The internal NeonGammon ID stays `bgsage` in stored
/// snapshots, settings and APIs; only its display names say NeonGammon.
/// `neongammon` is the Rust port of the same release, run in process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EngineId {
    Gnubg,
    NeonGammon,
    NeonGammonNative,
    /// The native port of BGBlitz's evaluator, reading the weights of a
    /// local BGBlitz install.
    TachiAi,
    /// PureTD: self-play RL engine embedded in process via `puretd-search`.
    PureTd,
}

impl EngineId {
    /// Either NeonGammon runtime: the Python wheel or the Rust port.
    pub(crate) const fn is_neongammon(self) -> bool {
        matches!(self, Self::NeonGammon | Self::NeonGammonNative)
    }

    /// Stored engine ID.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Gnubg => "gnubg",
            Self::NeonGammon => "bgsage",
            Self::NeonGammonNative => "neongammon",
            Self::TachiAi => "tachiai",
            Self::PureTd => "puretd",
        }
    }

    pub(crate) fn parse(id: &str) -> Option<Self> {
        match id {
            "gnubg" => Some(Self::Gnubg),
            "bgsage" => Some(Self::NeonGammon),
            "neongammon" => Some(Self::NeonGammonNative),
            "tachiai" => Some(Self::TachiAi),
            "puretd" => Some(Self::PureTd),
            _ => None,
        }
    }

    /// The engine for a stored ID, or an error naming the unsupported ID.
    pub(crate) fn require(id: &str) -> Result<Self> {
        Self::parse(id).ok_or_else(|| anyhow!("Unsupported engine {id}"))
    }

    /// User-facing short name.
    pub(crate) const fn display_name(self) -> &'static str {
        match self {
            Self::Gnubg => "GNUbg",
            Self::NeonGammon => "NeonGammon",
            Self::NeonGammonNative => "NeonGammon (native)",
            Self::TachiAi => "TachiAI",
            Self::PureTd => "PureTD",
        }
    }

    /// Full product name, as engines name themselves in analysis provenance.
    pub(crate) const fn product_name(self) -> &'static str {
        match self {
            Self::Gnubg => "GNU Backgammon",
            Self::NeonGammon => "NeonGammon",
            Self::NeonGammonNative => "NeonGammon (native)",
            Self::TachiAi => "TachiAI",
            Self::PureTd => "PureTD",
        }
    }

    /// Verified depths for `purpose` (`analysis`, `play`, `duel`), shared with
    /// client normalization through the configuration options.
    pub(crate) fn depths(self, purpose: &str) -> Vec<i32> {
        crate::configuration::engine_depths(self.id(), purpose)
    }

    pub(crate) fn min_threads(self) -> i32 {
        crate::configuration::engine_min_threads(self.id())
    }

    pub(crate) fn default_threads(self, purpose: &str) -> i32 {
        crate::configuration::engine_default_threads(self.id(), purpose)
    }

    /// GNUbg is the independent rules engine: it validates legal moves and
    /// drives the game loop, and it plays its own turns inside that loop.
    /// Other engines yield to it for every bot decision.
    pub(crate) const fn is_rules_engine(self) -> bool {
        match self {
            Self::Gnubg => true,
            Self::NeonGammon | Self::NeonGammonNative | Self::TachiAi | Self::PureTd => false,
        }
    }

    /// Whether the engine plays: bot play and engine duels.
    pub(crate) const fn plays(self) -> bool {
        match self {
            Self::Gnubg | Self::NeonGammon | Self::NeonGammonNative | Self::TachiAi => true,
            Self::PureTd => false,
        }
    }

    /// Whether the GNUbg `set threads` settings apply to this engine.
    /// NeonGammon threads come from its own verified profile; both NeonGammon
    /// runtimes share its thread settings.
    pub(crate) const fn uses_gnubg_threads(self) -> bool {
        self.is_rules_engine()
    }

    /// Whether selecting this engine requires a verified NeonGammon profile
    /// for the requested depth and thread count: a sidecar installation, or
    /// the bundled assets of the native engine.
    pub(crate) const fn requires_verified_profile(self) -> bool {
        match self {
            Self::Gnubg | Self::TachiAi | Self::PureTd => false,
            Self::NeonGammon | Self::NeonGammonNative => true,
        }
    }

    /// Whether the engine offers named opponent presets at all. The installed
    /// package decides availability (`SageSnapshot::supports_difficulty_presets`).
    pub(crate) const fn has_difficulty_presets(self) -> bool {
        match self {
            Self::Gnubg | Self::TachiAi | Self::PureTd => false,
            Self::NeonGammon | Self::NeonGammonNative => true,
        }
    }

    /// Whether the selective top-2 bot search is available at this depth.
    pub(crate) const fn supports_top_two(self, plies: i32) -> bool {
        match self {
            Self::Gnubg | Self::TachiAi | Self::PureTd => false,
            Self::NeonGammon | Self::NeonGammonNative => plies == 2,
        }
    }

    /// Deepest depth for practice answers, which stay quick: GNUbg or PureTD
    /// 3-ply (native 2-ply), NeonGammon or TachiAI 2-ply.
    pub(crate) const fn practice_max_plies(self) -> i32 {
        match self {
            Self::Gnubg | Self::PureTd => 3,
            Self::NeonGammon | Self::NeonGammonNative | Self::TachiAi => 2,
        }
    }

    /// Playing depth when a session selects this engine without a depth while
    /// the saved play depth belongs to another engine. `None` keeps the saved
    /// depth if this engine verifies it, else the shallowest verified depth.
    pub(crate) const fn play_plies_for_override(self) -> Option<i32> {
        match self {
            Self::Gnubg | Self::TachiAi | Self::PureTd => None,
            Self::NeonGammon | Self::NeonGammonNative => Some(2),
        }
    }
}

/// User-facing short name for a stored engine ID.
pub(crate) fn display_name(engine_id: &str) -> Option<&'static str> {
    EngineId::parse(engine_id).map(EngineId::display_name)
}

#[cfg(test)]
mod tests {
    use super::EngineId;

    const ALL: [EngineId; 5] = [
        EngineId::Gnubg,
        EngineId::NeonGammon,
        EngineId::NeonGammonNative,
        EngineId::TachiAi,
        EngineId::PureTd,
    ];

    #[test]
    fn stored_ids_round_trip() {
        for engine in ALL {
            assert_eq!(EngineId::parse(engine.id()), Some(engine));
        }
        assert_eq!(EngineId::NeonGammon.id(), "bgsage");
        assert_eq!(EngineId::NeonGammonNative.id(), "neongammon");
        assert_eq!(EngineId::TachiAi.id(), "tachiai");
        assert_eq!(EngineId::PureTd.id(), "puretd");
        assert_eq!(EngineId::parse("PureTD"), None);
        assert_eq!(EngineId::parse("TachiAI"), None);
        assert_eq!(EngineId::parse("NeonGammon"), None);
        assert_eq!(EngineId::parse("GNUbg"), None);
        assert!(EngineId::require("other").is_err());
    }

    #[test]
    fn names_stay_user_facing() {
        assert_eq!(super::display_name("gnubg"), Some("GNUbg"));
        assert_eq!(super::display_name("bgsage"), Some("NeonGammon"));
        assert_eq!(
            super::display_name("neongammon"),
            Some("NeonGammon (native)")
        );
        assert_eq!(super::display_name("tachiai"), Some("TachiAI"));
        assert_eq!(super::display_name("puretd"), Some("PureTD"));
        assert_eq!(super::display_name("xg"), None);
        assert_eq!(EngineId::Gnubg.product_name(), "GNU Backgammon");
        assert_eq!(EngineId::PureTd.product_name(), "PureTD");
    }

    #[test]
    fn every_engine_has_verified_depths_and_threads() {
        for engine in ALL {
            assert!(!engine.depths("analysis").is_empty(), "{engine:?}");
            for purpose in ["play", "duel"] {
                assert_eq!(
                    engine.depths(purpose).is_empty(),
                    !engine.plays(),
                    "{engine:?} {purpose}"
                );
            }
            assert!(engine.min_threads() >= 1);
            for purpose in ["analysis", "play"] {
                assert!(
                    engine.default_threads(purpose) >= engine.min_threads(),
                    "{engine:?} {purpose}"
                );
            }
            assert!(
                engine
                    .depths("analysis")
                    .contains(&engine.practice_max_plies())
            );
        }
        assert_eq!(EngineId::Gnubg.default_threads("analysis"), 1);
        assert_eq!(EngineId::Gnubg.default_threads("play"), 1);
        assert_eq!(EngineId::NeonGammon.default_threads("analysis"), 4);
        assert_eq!(EngineId::NeonGammon.default_threads("play"), 2);
        assert_eq!(EngineId::NeonGammonNative.default_threads("analysis"), 4);
        assert_eq!(EngineId::NeonGammonNative.default_threads("play"), 2);
    }

    #[test]
    fn capabilities_match_the_engines() {
        assert!(EngineId::Gnubg.is_rules_engine());
        assert!(!EngineId::NeonGammon.is_rules_engine());
        assert!(EngineId::NeonGammon.supports_top_two(2));
        assert!(!EngineId::NeonGammon.supports_top_two(3));
        assert!(!EngineId::Gnubg.supports_top_two(2));
        assert!(EngineId::NeonGammon.requires_verified_profile());
        assert!(EngineId::NeonGammonNative.requires_verified_profile());
        assert!(EngineId::NeonGammonNative.supports_top_two(2));
        assert!(!EngineId::NeonGammonNative.is_rules_engine());
        assert!(!EngineId::Gnubg.has_difficulty_presets());
        assert!(EngineId::TachiAi.plays());
        assert!(!EngineId::TachiAi.is_rules_engine());
        assert!(!EngineId::TachiAi.requires_verified_profile());
        assert!(!EngineId::TachiAi.supports_top_two(2));
        assert!(!EngineId::PureTd.plays());
        assert!(!EngineId::PureTd.is_rules_engine());
        assert!(!EngineId::PureTd.requires_verified_profile());
        assert!(!EngineId::PureTd.supports_top_two(2));
    }
}
